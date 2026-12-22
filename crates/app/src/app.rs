//! winit application: event loop handler, input mapping, per-frame update and drawing.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use book_state::Library;
use glam::Vec2;
use pdf_loader::{EngineConfig, PdfEngine, PdfEvent, RasterizerFactory};
use render_3d::{
    BookGeometry, BookRenderer, BookScene, Camera, CameraMode, Compositor, EnvSettings,
    Environment, GlassPanel, GpuClass, PageSlot, QualityGovernor, RoomLayout, TurnDir,
};
use ui_hud::{BookView, Hud, HudAction, HudModel, RecentEntry, SoundView, UpdateView};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Fullscreen, Window, WindowId};

use crate::gpu::{Frame, Gpu};
use crate::reader::Reader;
use crate::updates::UpdateState;

/// Events posted to the winit loop from other threads.
#[derive(Debug, Clone)]
pub enum UserEvent {
    /// The PDF engine has results waiting in its channel.
    PdfWake,
    /// Progress from the background update check.
    Update(updater::UpdateStatus),
    /// A live weather report (or why there isn't one).
    LiveWeather(Result<crate::live_weather::Report, String>),
}

pub struct Options {
    pub open: Option<PathBuf>,
    pub rasterizer: RasterizerFactory,
    /// Keep the library in memory (used by `--demo` so fake books don't hit the shelf).
    pub ephemeral_library: bool,
    /// Result of installing a staged update at launch, if it failed.
    pub update_error: Option<String>,
    pub check_updates: bool,
    /// `--no-sound`: never open the audio device.
    pub sound: bool,
}

/// State that only exists once the window and GPU are up.
struct Graphics {
    window: Arc<Window>,
    gpu: Gpu,
    book: BookRenderer,
    egui_ctx: egui::Context,
    egui_state: egui_winit::State,
    egui_renderer: egui_wgpu::Renderer,
    /// egui texture updates not yet applied (kept across skipped frames, e.g. minimised).
    egui_textures: egui::TexturesDelta,
    compositor: Compositor,
    governor: QualityGovernor,
}

#[derive(Default)]
struct Pointer {
    pos: Vec2,
    /// Left button: where it went down and whether it became a page drag.
    press: Option<Press>,
    pan_last: Option<Vec2>,
    rotate_last: Option<Vec2>,
    scroll_accum: f32,
    /// Left button went down on a shut cover (lifting it by hand).
    cover_press: Option<Vec2>,
}

struct Press {
    at: Vec2,
    side: Option<TurnDir>,
    grab_v: f32,
    dragging: bool,
    /// (time, world x) samples for flick velocity.
    samples: Vec<(Instant, f32)>,
}

pub struct App {
    engine: PdfEngine,
    library: Library,
    gfx: Option<Graphics>,
    reader: Option<Reader>,
    pending_open: Option<PathBuf>,
    camera: Camera,
    env: Environment,
    room: RoomLayout,
    weather_names: Vec<&'static str>,
    hud: Hud,
    recent: Vec<RecentEntry>,
    status: Option<(String, Instant)>,
    pointer: Pointer,
    modifiers: ModifiersState,
    last_frame: Instant,
    loading_pages: usize,
    frame_ms: f32,
    frames_presented: u64,
    /// Highlights, search hits, selection and sticky notes to draw, per page.
    page_marks: std::collections::HashMap<u32, Vec<render_3d::PageMark>>,
    /// Highlighter mode (drag selects text instead of turning pages).
    highlighter: bool,
    pen_color: u8,
    /// Text being dragged over with the highlighter.
    selection: Option<crate::annotations::Selection>,
    prefs: crate::prefs::Prefs,
    /// Earliest time for the next frame when the quality level caps the frame rate.
    next_frame_at: Option<Instant>,
    /// The previous frame was drawn because something was animating (for frame timing).
    animating_last_frame: bool,
    updates: UpdateState,
    audio: audio::Audio,
    page_sounds: crate::sounds::PageSounds,
    exit_requested: bool,
    window_focused: bool,
    tracker: crate::study::ReadingTracker,
    focus: crate::study::FocusTimer,
    review: crate::study::Review,
    speaker: crate::speech::Speaker,
    /// Read aloud is on (keeps going page after page).
    read_aloud: bool,
    /// Cached statistics for the HUD, and when they were read.
    stats: StatsCache,
    /// Recent books standing on the shelf: (file, title, spine).
    shelf: Vec<(PathBuf, String, render_3d::ShelfBook)>,
    /// Spine under the pointer.
    shelf_hover: Option<usize>,
    proxy: EventLoopProxy<UserEvent>,
    live: LiveWeather,
    /// When the tea was last poured (steam fades as it cools).
    tea_poured: Instant,
    /// How much the cat is purring, 0..1 (fades after a stroke).
    purr: f32,
    radio: (audio::Station, f32),
}

/// Tea stays steaming for this long.
const TEA_COOLS: Duration = Duration::from_secs(40 * 60);

/// Opt-in live weather state.
#[derive(Default)]
struct LiveWeather {
    enabled: bool,
    city: String,
    report: Option<crate::live_weather::Report>,
    status: String,
    next_fetch: Option<Instant>,
    in_flight: bool,
}

#[derive(Default)]
struct StatsCache {
    at: Option<Instant>,
    streak: i64,
    week: Vec<(String, i64, i64)>,
    total: book_state::ReadingTotals,
    book: Option<book_state::ReadingTotals>,
    cards_due: usize,
}

impl App {
    pub fn new(proxy: EventLoopProxy<UserEvent>, options: Options) -> Self {
        let proxy_keep = proxy.clone();
        let mut updates = UpdateState::new(proxy.clone(), updater::UpdateStatus::Checking);
        match &options.update_error {
            Some(e) => updates.set(updater::UpdateStatus::Failed(e.clone())),
            None if options.check_updates => updates.check(),
            None => updates.set(updater::UpdateStatus::Disabled("turned off".into())),
        }
        let engine = PdfEngine::start(options.rasterizer, EngineConfig::default(), move || {
            let _ = proxy.send_event(UserEvent::PdfWake);
        });
        let db_path = crate::paths::library_db();
        let library = if options.ephemeral_library {
            Library::open_in_memory()
        } else {
            Library::open(&db_path)
        }
        .unwrap_or_else(|e| {
            log::error!(
                "could not open {}: {e}; using an in-memory library",
                db_path.display()
            );
            Library::open_in_memory().expect("in-memory sqlite")
        });
        log::info!("library: {}", db_path.display());

        let room = RoomLayout::new(&BookGeometry::new(0.75, 60, 0.5))
            .with_theme(crate::room_settings::load(&library).theme);
        let prefs = crate::prefs::Prefs::load(&library);
        let (volume, muted) = crate::sounds::load_settings(&library);
        let audio = if options.sound {
            audio::Audio::start(volume, muted, Some(crate::paths::data_dir().join("sounds")))
        } else {
            audio::Audio::disabled("sound turned off (--no-sound)")
        };
        let radio = crate::sounds::load_radio(&library);
        let mut env = Environment::new(
            crate::room_settings::load(&library),
            crate::room_settings::local_hour(),
        );
        env.calendar_season = crate::room_settings::calendar_season(false);
        env.snap();
        let mut camera = Camera::new(Vec2::new(1280.0, 800.0));
        camera.set_bounds(room.inner_min(), room.inner_max());
        camera.set_head(room.head);
        let pen_color = library
            .setting("ui.pen")
            .ok()
            .flatten()
            .and_then(|v| v.parse::<u8>().ok())
            .unwrap_or(0)
            % ui_hud::HIGHLIGHT_COLORS.len() as u8;
        let tracker = crate::study::ReadingTracker::new(&library);
        let focus = crate::study::FocusTimer::new(&library);
        let speech_rate = library
            .setting("speech.rate")
            .ok()
            .flatten()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let mut app = Self {
            window_focused: true,
            tracker,
            focus,
            review: Default::default(),
            speaker: crate::speech::Speaker::new(speech_rate),
            read_aloud: false,
            stats: StatsCache::default(),
            shelf: Vec::new(),
            shelf_hover: None,
            live: LiveWeather {
                enabled: library.setting("weather.live").ok().flatten().as_deref() == Some("1"),
                city: library
                    .setting("weather.city")
                    .ok()
                    .flatten()
                    .unwrap_or_default(),
                next_fetch: Some(Instant::now()),
                ..Default::default()
            },
            proxy: proxy_keep,
            tea_poured: Instant::now(),
            purr: 0.0,
            radio,
            engine,
            library,
            gfx: None,
            reader: None,
            pending_open: None,
            camera,
            env,
            room,
            weather_names: crate::room_settings::weather_names(),
            hud: Hud::new(),
            recent: Vec::new(),
            status: None,
            pointer: Pointer::default(),
            modifiers: ModifiersState::empty(),
            last_frame: Instant::now(),
            loading_pages: 0,
            frame_ms: 0.0,
            frames_presented: 0,
            page_marks: Default::default(),
            highlighter: false,
            pen_color,
            selection: None,
            prefs,
            next_frame_at: None,
            animating_last_frame: false,
            updates,
            audio,
            page_sounds: Default::default(),
            exit_requested: false,
        };
        app.refresh_recent();
        if app.radio.0 != audio::Station::Off {
            app.audio.set_radio(app.radio.0, app.radio.1);
        }
        if let Some(path) = options.open {
            app.open_book(&path);
        }
        app
    }

    // ------------------------------------------------------------------ books

    fn open_book(&mut self, path: &Path) {
        log::info!("opening {}", path.display());
        self.save_progress();
        self.pending_open = Some(path.to_path_buf());
        self.engine.open(path);
        self.set_status(format!(
            "Opening {}…",
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
    }

    fn close_book(&mut self) {
        self.save_progress();
        self.reader = None;
        self.selection = None;
        self.read_aloud = false;
        self.speaker.stop();
        self.hud.search_open = false;
        if let Some(g) = &mut self.gfx {
            g.book.clear_pages();
            g.window.set_title("Bookify");
        }
        self.hud.shelf_open = true;
    }

    fn save_window_placement(&self) {
        let Some(g) = &self.gfx else { return };
        let w = &g.window;
        let maximized = w.is_maximized();
        // When maximised, keep the previous normal placement so un-maximising works.
        if maximized {
            if let Some(mut p) = crate::prefs::WindowPlacement::load(&self.library) {
                p.maximized = true;
                p.save(&self.library);
                return;
            }
        }
        if let Ok(pos) = w.outer_position() {
            let size = w.inner_size();
            crate::prefs::WindowPlacement {
                x: pos.x,
                y: pos.y,
                width: size.width,
                height: size.height,
                maximized,
            }
            .save(&self.library);
        }
    }

    fn save_progress(&self) {
        if let Some(r) = &self.reader {
            if let Err(e) = self.library.set_progress(r.book_id, r.progress_page()) {
                log::warn!("saving progress failed: {e}");
            }
        }
    }

    fn refresh_recent(&mut self) {
        let books = self.library.recent_books(20).unwrap_or_default();
        self.shelf = books
            .iter()
            .filter(|b| b.path.exists())
            .map(|b| {
                (
                    b.path.clone(),
                    b.title.clone(),
                    crate::bookobj::shelf_book(&b.title, b.page_count, b.cover_rgb),
                )
            })
            .collect();
        self.recent = books
            .into_iter()
            .map(|b| RecentEntry {
                missing: !b.path.exists(),
                path: b.path,
                title: b.title,
                page_count: b.page_count,
                current_page: b.current_page,
            })
            .collect();
    }

    fn set_status(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), Instant::now()));
    }

    fn pick_file(&mut self) {
        let mut dialog = rfd::FileDialog::new()
            .add_filter(
                "Books (PDF, EPUB, comics)",
                &pdf_loader::SUPPORTED_EXTENSIONS,
            )
            .add_filter("PDF documents", &["pdf"])
            .add_filter("EPUB e-books", &["epub"])
            .add_filter("Comic archives", &["cbz"])
            .set_title("Open a book");
        if let Some(dir) = self
            .reader
            .as_ref()
            .and_then(|r| r.info.path.parent().map(Path::to_path_buf))
        {
            dialog = dialog.set_directory(dir);
        }
        // Blocking native dialog; fine for a reader (nothing animates while it is open).
        // TODO: switch to rfd::AsyncFileDialog if background page uploads should continue.
        if let Some(path) = dialog.pick_file() {
            self.open_book(&path);
        }
    }

    fn handle_pdf_events(&mut self) {
        let events: Vec<PdfEvent> = self.engine.poll().collect();
        for ev in events {
            match ev {
                PdfEvent::BackendFailed(msg) => {
                    self.set_status(format!("PDF engine unavailable: {msg}"))
                }
                PdfEvent::Opened(info) => {
                    if self.pending_open.as_deref() != Some(info.path.as_path()) {
                        continue; // superseded by a later open
                    }
                    self.pending_open = None;
                    if let Some(g) = &mut self.gfx {
                        g.book.clear_pages();
                        g.window.set_title(&format!("{} — Bookify", info.title));
                    }
                    match Reader::new(info, &self.library) {
                        Ok(reader) => {
                            self.set_status("Click the cover (or press →) to open the book.");
                            // Extract text for search/highlighting, nearest pages first.
                            let n = reader.info.page_count;
                            let here = reader.progress_page().min(n.saturating_sub(1));
                            self.engine
                                .request_text(reader.doc, (here..n).chain(0..here));
                            self.reader = Some(reader);
                            self.hud.shelf_open = false;
                            self.frame_camera();
                            self.refresh_recent();
                        }
                        Err(e) => self.set_status(format!("Could not register book: {e}")),
                    }
                }
                PdfEvent::OpenFailed { path, error, .. } => {
                    if self.pending_open.as_deref() == Some(path.as_path()) {
                        self.pending_open = None;
                    }
                    self.set_status(format!("Could not open {}: {error}", path.display()));
                }
                PdfEvent::PageReady(img) => {
                    if let (Some(r), Some(g)) = (&mut self.reader, &mut self.gfx) {
                        if img.doc == r.doc {
                            g.book.upload_page(&g.gpu.device, &g.gpu.queue, &img);
                            if img.key.page == 0 && r.cover_color.is_none() {
                                let c = crate::bookobj::cover_color(&img, &r.info.title);
                                r.cover_color = Some(c);
                                let _ = self
                                    .library
                                    .set_cover_color(r.book_id, crate::bookobj::to_rgb(c));
                                self.refresh_recent();
                            }
                        }
                    }
                }
                PdfEvent::TextReady { doc, text } => {
                    if let Some(r) = &mut self.reader {
                        if doc == r.doc {
                            r.add_text(text);
                        }
                    }
                }
                PdfEvent::PageFailed { key, error, .. } => {
                    log::warn!("page {} failed: {error}", key.page)
                }
            }
        }
    }

    fn frame_camera(&mut self) {
        let geom = self
            .reader
            .as_ref()
            .map_or(BookGeometry::new(0.75, 60, 0.5), |r| r.geometry());
        self.camera.frame_book(geom.cover_half_extents());
    }

    /// Change the room settings, save them, and redraw.
    fn update_room(&mut self, f: impl FnOnce(&mut EnvSettings)) {
        let mut s = self.env.settings;
        f(&mut s);
        if s != self.env.settings {
            let old = self.env.settings;
            if s.lamp_on != old.lamp_on {
                self.audio.play(audio::Sfx::Switch { on: s.lamp_on });
            }
            if s.ceiling_on != old.ceiling_on {
                self.audio.play(audio::Sfx::Switch { on: s.ceiling_on });
            }
            self.env.settings = s;
            crate::room_settings::save(&self.library, &s);
            if s.theme != old.theme {
                self.set_theme(s.theme);
            }
        }
    }

    /// Move to another room: rebuild it and keep the camera inside its walls.
    fn set_theme(&mut self, theme: render_3d::RoomTheme) {
        self.room = RoomLayout::new(&BookGeometry::new(0.75, 60, 0.5)).with_theme(theme);
        self.camera
            .set_bounds(self.room.inner_min(), self.room.inner_max());
        self.camera.set_head(self.room.head);
        self.shelf_hover = None;
    }

    // ------------------------------------------------------------------ HUD actions

    fn apply(&mut self, action: HudAction) {
        match action {
            HudAction::OpenFileDialog => self.pick_file(),
            HudAction::OpenRecent(p) => self.open_book(&p),
            HudAction::ForgetRecent(p) => {
                if let Some(b) = self
                    .library
                    .recent_books(100)
                    .unwrap_or_default()
                    .into_iter()
                    .find(|b| b.path == p)
                {
                    let _ = self.library.forget_book(b.id);
                }
                self.refresh_recent();
            }
            HudAction::CloseBook => self.close_book(),
            HudAction::GoToPage(p) => {
                if let Some(r) = &mut self.reader {
                    r.go_to_page(p);
                }
            }
            HudAction::NextPage => self.flip(TurnDir::Forward),
            HudAction::PrevPage => self.flip(TurnDir::Backward),
            HudAction::ResetView => self.camera.reset(),
            HudAction::Zoom(f) => {
                let centre = self.camera.viewport() * 0.5;
                self.camera.zoom_at(f, centre);
            }
            HudAction::ToggleBookmark => self.toggle_bookmark(),
            HudAction::SaveNote { page, text } => {
                if let Some(r) = &mut self.reader {
                    if let Err(e) = self.library.save_note(r.book_id, page, &text) {
                        self.status = Some((format!("Saving note failed: {e}"), Instant::now()));
                    }
                    let _ = r.reload_annotations(&self.library);
                }
            }
            HudAction::ToggleLamp => self.update_room(|s| s.lamp_on = !s.lamp_on),
            HudAction::SetRoom(c) => {
                let new = crate::room_settings::from_controls(&c);
                self.update_room(|s| *s = new);
            }
            HudAction::ToggleLookAround => self.camera.toggle_look_around(),
            HudAction::Search(q) => {
                if let Some(r) = &mut self.reader {
                    r.search(&q);
                    if !r.search_hits.is_empty() {
                        r.step_hit(1);
                        self.hud.follow_search_hit();
                    }
                }
            }
            HudAction::SearchStep(step) => {
                if let Some(r) = &mut self.reader {
                    r.step_hit(step);
                    self.hud.follow_search_hit();
                }
            }
            HudAction::GoToHit(i) => {
                if let Some(r) = &mut self.reader {
                    r.go_to_hit(i as isize);
                }
            }
            HudAction::ToggleHighlighter => {
                self.highlighter = !self.highlighter;
                self.selection = None;
            }
            HudAction::SetPenColor(c) => {
                self.pen_color = if c == ui_hud::ERASER {
                    c
                } else {
                    c % ui_hud::HIGHLIGHT_COLORS.len() as u8
                };
                self.highlighter = true;
                let _ = self
                    .library
                    .set_setting("ui.pen", &self.pen_color.to_string());
            }
            HudAction::DeleteHighlight(id) => {
                let r = self.library.delete_highlight(id);
                self.after_highlight_change(r);
            }
            HudAction::SetHighlightNote { id, note } => {
                let r = self.library.set_highlight_note(id, &note);
                self.after_highlight_change(r);
            }
            HudAction::SetHighlightColor { id, color } => {
                let r = self.library.set_highlight_color(id, color);
                self.after_highlight_change(r);
            }
            HudAction::Export(format) => self.export(format),
            HudAction::FocusStart => {
                self.focus.start();
                self.audio.play(audio::Sfx::Chime { rising: false });
            }
            HudAction::FocusPause => self.focus.toggle_pause(),
            HudAction::FocusSkip => {
                if let Some(ev) = self.focus.skip() {
                    self.on_focus_event(ev);
                }
            }
            HudAction::FocusStop => self.focus.stop(),
            HudAction::SetFocusLengths { focus, rest } => {
                self.focus.focus_minutes = focus;
                self.focus.break_minutes = rest;
                self.focus.save(&self.library);
            }
            HudAction::StartReview => {
                let book = self.reader.as_ref().map(|r| r.book_id);
                self.review.start(&self.library, book);
                self.stats.at = None;
            }
            HudAction::GradeCard(g) => {
                let grade = match g {
                    0 => book_state::Grade::Again,
                    1 => book_state::Grade::Hard,
                    2 => book_state::Grade::Good,
                    _ => book_state::Grade::Easy,
                };
                self.review.answer(&self.library, grade);
                self.stats.at = None;
            }
            HudAction::ToggleReadAloud => self.toggle_read_aloud(),
            HudAction::SetRadio { station, volume } => {
                let st = audio::Station::ALL
                    .get(station)
                    .copied()
                    .unwrap_or_default();
                self.radio = (st, volume.clamp(0.0, 1.0));
                self.audio.set_radio(st, self.radio.1);
                crate::sounds::save_radio(&self.library, st, self.radio.1);
            }
            HudAction::SetLiveWeather(on) => {
                self.live.enabled = on;
                let _ = self
                    .library
                    .set_setting("weather.live", if on { "1" } else { "0" });
                if on {
                    self.live.next_fetch = Some(Instant::now());
                    if let Some(r) = &self.live.report {
                        self.env.settings.weather = r.weather;
                    }
                    if self.live.city.trim().is_empty() {
                        self.live.status = "Type your town and press Set.".into();
                    }
                } else {
                    // Back to the weather picked by hand.
                    self.env.settings.weather = crate::room_settings::load(&self.library).weather;
                    self.live.status.clear();
                }
            }
            HudAction::SetWeatherCity(city) => {
                self.live.city = city;
                self.live.report = None;
                let _ = self.library.set_setting("weather.city", &self.live.city);
                self.live.next_fetch = Some(Instant::now());
                self.live.in_flight = false;
            }
            HudAction::SetSpeechRate(r) => {
                self.speaker.rate = r.clamp(-5, 5);
                let _ = self
                    .library
                    .set_setting("speech.rate", &self.speaker.rate.to_string());
            }
            HudAction::ToggleMute => {
                let m = !self.audio.muted();
                self.audio.set_muted(m);
                crate::sounds::save_settings(&self.library, &self.audio);
            }
            HudAction::SetQuality(i) => {
                self.prefs.set_quality_index(i);
                if let Some(g) = &mut self.gfx {
                    g.governor.set_setting(self.prefs.quality);
                }
                self.prefs.save(&self.library);
            }
            HudAction::SetGlass(i) => {
                self.prefs.glass = i.min(2);
                self.prefs.save(&self.library);
            }
            HudAction::SetUiScale(v) => {
                self.prefs.ui_scale = v.clamp(0.8, 2.0);
                if let Some(g) = &self.gfx {
                    g.egui_ctx.set_zoom_factor(self.prefs.ui_scale);
                }
                self.prefs.save(&self.library);
            }
            HudAction::SetHighContrast(on) => {
                self.prefs.high_contrast = on;
                self.prefs.save(&self.library);
            }
            HudAction::SetVolume(v) => {
                self.audio.set_volume(v);
                crate::sounds::save_settings(&self.library, &self.audio);
            }
            HudAction::DismissStatus => self.status = None,
            HudAction::RestartToUpdate => {
                self.save_progress();
                match crate::updates::relaunch() {
                    Ok(()) => self.exit_requested = true,
                    Err(e) => self.set_status(format!("Could not restart: {e}")),
                }
            }
            HudAction::CheckForUpdates => self.updates.check(),
            HudAction::SaveGithubToken(t) => {
                if let Err(e) = self.updates.save_token(&t) {
                    self.set_status(format!("Could not save the token: {e}"));
                }
            }
            HudAction::ClearGithubToken => {
                if let Err(e) = self.updates.clear_token() {
                    self.set_status(format!("Could not remove the token: {e}"));
                }
            }
        }
    }

    fn flip(&mut self, dir: TurnDir) {
        let Some(r) = &mut self.reader else { return };
        if !r.cover.is_open() {
            // A shut book: "next" lifts the cover.
            if dir == TurnDir::Forward && r.cover.target > 0.0 {
                r.cover.open();
                self.audio.play(audio::Sfx::PageTurn);
            }
            return;
        }
        if dir == TurnDir::Backward && r.spread() == 0 && r.turner.is_idle() {
            // Before the first page: shut the book.
            r.close_cover();
            self.audio.play(audio::Sfx::PageTurn);
            return;
        }
        r.turner.flip(dir);
    }

    fn after_highlight_change<T>(&mut self, result: Result<T, impl std::fmt::Display>) {
        if let Err(e) = result {
            self.set_status(format!("Saving highlight failed: {e}"));
        }
        if let Some(r) = &mut self.reader {
            let _ = r.reload_annotations(&self.library);
        }
    }

    /// Save notes and highlights as Markdown or Word, next to the book by default.
    fn export(&mut self, format: ui_hud::ExportFormat) {
        let Some(r) = &self.reader else { return };
        let (ext, name) = match format {
            ui_hud::ExportFormat::Markdown => ("md", "Markdown"),
            ui_hud::ExportFormat::Word => ("docx", "Word document"),
        };
        let stem: String = r
            .info
            .title
            .chars()
            .map(|c| if r#"<>:"/\|?*"#.contains(c) { '_' } else { c })
            .collect();
        let mut dialog = rfd::FileDialog::new()
            .set_title("Export notes & highlights")
            .add_filter(name, &[ext])
            .set_file_name(format!("{} - notes.{ext}", stem.trim()));
        if let Some(dir) = r.info.path.parent() {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.save_file() else {
            return;
        };
        let data = crate::annotations::ExportData {
            title: &r.info.title,
            highlights: &r.highlights,
            notes: &r.notes,
        };
        let result = match format {
            ui_hud::ExportFormat::Markdown => crate::annotations::write_markdown(&data, &path),
            ui_hud::ExportFormat::Word => crate::annotations::to_docx(&data, &path),
        };
        match result {
            Ok(()) => self.set_status(format!("Exported to {}", path.display())),
            Err(e) => self.set_status(format!("Export failed: {e}")),
        }
    }

    /// The page and page coordinates (0..1, top-left origin) under a screen point.
    fn page_at(&self, px: Vec2) -> Option<(u32, f32, f32)> {
        let r = self.reader.as_ref()?;
        if !r.turner.is_idle() {
            return None;
        }
        let g = r.geometry();
        let (p, side, _) = self.pick(px)?;
        let (left, right) = r.visible_pages();
        let v = (g.page_h * 0.5 - p.y) / g.page_h;
        match side? {
            TurnDir::Forward => Some((right?, p.x / g.page_w, v)),
            TurnDir::Backward => Some((left?, (p.x + g.page_w) / g.page_w, v)),
        }
    }

    /// Page coordinates of a screen point on the plane of a visible page (may be
    /// outside 0..1).
    fn uv_on_page(&self, px: Vec2, page: u32) -> Option<(f32, f32)> {
        let r = self.reader.as_ref()?;
        let g = r.geometry();
        let (p, _, _) = self.pick(px)?;
        let v = (g.page_h * 0.5 - p.y) / g.page_h;
        match r.visible_pages() {
            (_, Some(rp)) if rp == page => Some((p.x / g.page_w, v)),
            (Some(lp), _) if lp == page => Some(((p.x + g.page_w) / g.page_w, v)),
            _ => None,
        }
    }

    /// Character index under a screen point, if that page's text is known.
    fn char_at(&self, px: Vec2) -> Option<(u32, usize)> {
        let (page, u, v) = self.page_at(px)?;
        let t = self.reader.as_ref()?.text.get(&page)?;
        Some((page, t.char_near(u, v)?))
    }

    /// Store the dragged selection as a highlight.
    fn finish_selection(&mut self) {
        let Some(sel) = self.selection.take() else {
            return;
        };
        let Some(r) = &mut self.reader else { return };
        let Some(t) = r.text.get(&sel.page).cloned() else {
            return;
        };
        let (a, b) = sel.range();
        let eraser = self.pen_color == ui_hud::ERASER;
        let pen = if eraser {
            crate::annotations::Pen::Eraser
        } else {
            crate::annotations::Pen::Color(self.pen_color)
        };
        let (a, b) = if eraser && b - a <= 1 {
            // A click with the eraser removes the whole highlight under it.
            match r
                .highlights
                .iter()
                .find(|h| h.page == sel.page && (h.start as usize) <= a && a < h.end as usize)
            {
                Some(h) => (h.start as usize, h.end as usize),
                None => return,
            }
        } else {
            t.expand_to_words(a, b)
        };
        if !eraser && t.text_range(a, b).trim().chars().count() < 2 {
            return;
        }
        let edit =
            crate::annotations::plan_stroke(&r.highlights, sel.page, a as u32, b as u32, pen);
        let text = |s: u32, e: u32| t.text_range(s as usize, e as usize);
        let lib = &self.library;
        let book = r.book_id;
        let result = (|| -> Result<(), book_state::LibraryError> {
            for id in &edit.delete {
                lib.delete_highlight(*id)?;
            }
            for &(id, s, e) in &edit.resize {
                lib.set_highlight_range(id, s, e, &text(s, e))?;
            }
            for (s, e, color, note) in &edit.insert {
                let id = lib.add_highlight(book, sel.page, *s, *e, &text(*s, *e), *color)?;
                if !note.is_empty() {
                    lib.set_highlight_note(id, note)?;
                }
            }
            Ok(())
        })();
        self.after_highlight_change(result);
    }

    fn rebuild_marks(&mut self) {
        let Some(r) = &self.reader else {
            self.page_marks.clear();
            return;
        };
        let (l, rt) = r.visible_pages();
        let base = l.or(rt).unwrap_or(0);
        // The open spread plus the sheets that can be mid-turn.
        let wanted = |p: u32| p + 3 >= base && p <= base + 4;
        self.page_marks = crate::annotations::build_marks(
            &r.text,
            &r.highlights,
            &r.search_hits,
            self.selection,
            r.notes.iter().map(|(p, _)| *p),
            wanted,
        );
        // The hit being looked at glows a little stronger: draw it twice.
        if let Some(hit) = r.search_current.and_then(|i| r.search_hits.get(i)) {
            if let (true, Some(t)) = (wanted(hit.page), r.text.get(&hit.page)) {
                let v = self.page_marks.entry(hit.page).or_default();
                v.extend(t.rects_for(hit.start, hit.end).into_iter().map(|rect| {
                    render_3d::PageMark {
                        rect,
                        color: crate::annotations::SEARCH_COLOR,
                        kind: render_3d::MarkKind::Search,
                    }
                }));
            }
        }
    }

    fn on_focus_event(&mut self, ev: crate::study::FocusEvent) {
        use crate::study::FocusEvent;
        self.focus.save(&self.library);
        match ev {
            FocusEvent::BreakStarted => {
                self.audio.play(audio::Sfx::Chime { rising: true });
                self.set_status("Time for a break: stretch, look out of the window.");
            }
            FocusEvent::FocusStarted => {
                self.audio.play(audio::Sfx::Chime { rising: false });
                self.set_status("Break's over. Back to the book.");
            }
        }
    }

    fn toggle_read_aloud(&mut self) {
        self.read_aloud = !self.read_aloud && self.reader.is_some();
        if !self.read_aloud {
            self.speaker.stop();
        }
    }

    /// Keep read-aloud going: speak the visible pages in order, then turn the page.
    fn drive_speech(&mut self) {
        if !self.read_aloud {
            return;
        }
        let Some(r) = &mut self.reader else {
            self.read_aloud = false;
            self.speaker.stop();
            return;
        };
        if !r.turner.is_idle() {
            return;
        }
        let (left, right) = r.visible_pages();
        let visible: Vec<u32> = [left, right].into_iter().flatten().collect();
        // The reader turned away from the page being spoken: start over on this spread.
        if self.speaker.page.is_some_and(|p| !visible.contains(&p)) {
            self.speaker.stop();
        }
        if self.speaker.is_speaking() {
            self.tracker.activity();
            return;
        }
        let next = match self.speaker.page {
            None => visible.first().copied(),
            Some(p) => visible.iter().copied().find(|v| *v > p),
        };
        match next {
            Some(page) => {
                let Some(text) = r.text.get(&page) else {
                    return; // still extracting; try again next tick
                };
                let words = crate::speech::speakable(&text.string());
                if words.is_empty() {
                    // A blank or picture-only page: count it as read.
                    self.speaker.page = Some(page);
                    return;
                }
                if let Err(e) = self.speaker.speak(page, &words) {
                    self.read_aloud = false;
                    self.set_status(format!("Read aloud: {e}"));
                }
            }
            None => {
                let last = r.info.page_count.saturating_sub(1);
                if visible.contains(&last) {
                    self.read_aloud = false;
                    self.speaker.stop();
                    self.set_status("Finished reading aloud: that was the last page.");
                } else {
                    self.speaker.page = None;
                    r.turner.flip(TurnDir::Forward);
                }
            }
        }
    }

    fn refresh_stats(&mut self) {
        if self
            .stats
            .at
            .is_some_and(|t| t.elapsed() < Duration::from_secs(5))
        {
            return;
        }
        self.tracker.flush(&self.library);
        let today = crate::study::today();
        let days = self.library.reading_days(today - 6).unwrap_or_default();
        self.stats.week = (today - 6..=today)
            .map(|d| {
                let log = days
                    .iter()
                    .find(|l| l.day == d)
                    .copied()
                    .unwrap_or_default();
                (crate::study::weekday_label(d), log.seconds, log.pages)
            })
            .collect();
        self.stats.streak = self.library.reading_streak(today).unwrap_or(0);
        self.stats.total = self.library.reading_totals(None).unwrap_or_default();
        self.stats.book = self
            .reader
            .as_ref()
            .and_then(|r| self.library.reading_totals(Some(r.book_id)).ok());
        self.stats.cards_due = self
            .library
            .due_count(self.reader.as_ref().map(|r| r.book_id), today)
            .unwrap_or(0);
        self.stats.at = Some(Instant::now());
    }

    fn tea_heat(&self) -> f32 {
        (1.0 - self.tea_poured.elapsed().as_secs_f32() / TEA_COOLS.as_secs_f32()).clamp(0.0, 1.0)
    }

    fn low_quality(&self) -> bool {
        self.gfx
            .as_ref()
            .is_some_and(|g| g.governor.level() == render_3d::QualityLevel::Low)
    }

    /// The cat and the steam move slowly; they get a few frames a second, and none at
    /// the lowest quality (to save power on weak PCs).
    fn life_animating(&self) -> bool {
        let moving_room = matches!(
            self.env.settings.theme,
            render_3d::RoomTheme::Train | render_3d::RoomTheme::Cabin
        );
        !self.low_quality() && (self.env.settings.cat || self.tea_heat() > 0.01 || moving_room)
    }

    /// Start a live weather fetch when one is due.
    fn poll_live_weather(&mut self) {
        let live = &mut self.live;
        if !live.enabled || live.in_flight || live.city.trim().is_empty() {
            return;
        }
        if live.next_fetch.is_some_and(|t| Instant::now() < t) {
            return;
        }
        live.in_flight = true;
        if live.report.is_none() {
            live.status = format!("Looking up the weather in {}…", live.city.trim());
        }
        crate::live_weather::fetch_in_background(live.city.clone(), self.proxy.clone());
    }

    fn toggle_bookmark(&mut self) {
        if let Some(r) = &mut self.reader {
            if let Err(e) = r.toggle_bookmark(&self.library) {
                self.status = Some((format!("Bookmark failed: {e}"), Instant::now()));
            }
        }
    }

    // ------------------------------------------------------------------ input

    fn on_key(&mut self, event: &KeyEvent) {
        if event.state != ElementState::Pressed {
            return;
        }
        let ctrl = self.modifiers.control_key();
        // The flashcard window answers with Space and 1–4 itself.
        if self.hud.cards_open {
            let card_key = match &event.logical_key {
                Key::Named(NamedKey::Space) => true,
                Key::Character(c) => matches!(c.as_str(), "1" | "2" | "3" | "4"),
                _ => false,
            };
            if card_key {
                return;
            }
        }
        match &event.logical_key {
            Key::Named(NamedKey::ArrowRight | NamedKey::PageDown | NamedKey::Space) => {
                self.flip(TurnDir::Forward)
            }
            Key::Named(NamedKey::ArrowLeft | NamedKey::PageUp | NamedKey::Backspace) => {
                self.flip(TurnDir::Backward)
            }
            Key::Named(NamedKey::Home) => self.apply(HudAction::GoToPage(0)),
            Key::Named(NamedKey::End) => {
                if let Some(n) = self.reader.as_ref().map(|r| r.info.page_count) {
                    self.apply(HudAction::GoToPage(n.saturating_sub(1)));
                }
            }
            Key::Named(NamedKey::F11) => {
                if let Some(g) = &self.gfx {
                    let fs = g.window.fullscreen().is_some();
                    g.window
                        .set_fullscreen((!fs).then_some(Fullscreen::Borderless(None)));
                }
            }
            Key::Named(NamedKey::Escape) => {
                if let Some(g) = self
                    .gfx
                    .as_ref()
                    .filter(|g| g.window.fullscreen().is_some())
                {
                    g.window.set_fullscreen(None);
                } else if self.selection.is_some() {
                    self.selection = None;
                } else if self.highlighter {
                    self.highlighter = false;
                } else {
                    let had_search = self.hud.search_open;
                    self.hud.close_panels();
                    if had_search {
                        self.apply(HudAction::Search(String::new()));
                    }
                }
            }
            Key::Character(c) => match c.as_str() {
                "o" | "O" if ctrl => self.pick_file(),
                "f" | "F" if ctrl => {
                    if self.reader.is_some() {
                        self.hud.open_search();
                    }
                }
                "h" | "H" if ctrl => self.apply(HudAction::ToggleHighlighter),
                "t" | "T" => self.hud.focus_open = !self.hud.focus_open,
                "r" | "R" if !ctrl => self.toggle_read_aloud(),
                "d" | "D" if !ctrl => self.update_room(|s| s.dark_ink = !s.dark_ink),
                "b" | "B" => self.toggle_bookmark(),
                "l" | "L" => self.apply(HudAction::ToggleLamp),
                "c" | "C" if !ctrl => self.update_room(|s| s.ceiling_on = !s.ceiling_on),
                "w" | "W" => self.update_room(|s| s.weather = s.weather.next()),
                "v" | "V" => self.camera.toggle_look_around(),
                "m" | "M" => self.apply(HudAction::ToggleMute),
                "," if ctrl => self.hud.settings_open = !self.hud.settings_open,
                "h" | "H" => self.hud.visible = !self.hud.visible,
                "0" => self.camera.reset(),
                "+" | "=" => self.apply(HudAction::Zoom(0.8)),
                "-" | "_" => self.apply(HudAction::Zoom(1.25)),
                _ => {}
            },
            _ => {}
        }
    }

    /// Book-plane point under the cursor, and which page (if any) it is on.
    fn pick(&self, px: Vec2) -> Option<(Vec2, Option<TurnDir>, f32)> {
        let r = self.reader.as_ref()?;
        let g = r.geometry();
        let p = self
            .camera
            .pick_plane(px, (g.left_top() + g.right_top()) * 0.5)?;
        let on_page = p.x.abs() <= g.page_w && p.y.abs() <= g.page_h * 0.5;
        let side = on_page.then_some(if p.x >= 0.0 {
            TurnDir::Forward
        } else {
            TurnDir::Backward
        });
        let grab_v = (p.y / g.page_h + 0.5).clamp(0.0, 1.0);
        Some((p, side, grab_v))
    }

    fn on_mouse_button(&mut self, button: MouseButton, state: ElementState) {
        match (button, state) {
            (MouseButton::Left, ElementState::Pressed) => {
                // The cat (a stroke makes it purr) and the mug (a fresh cup of tea).
                let (origin, dir) = self.camera.ray(self.pointer.pos);
                let (lo, hi) = render_3d::life::cat_bounds(&self.room);
                if self.env.settings.cat && render_3d::ray_box(origin, dir, lo, hi).is_some() {
                    if self.purr < 0.3 {
                        self.audio.play(audio::Sfx::Purr);
                    }
                    self.purr = 1.0;
                    return;
                }
                let (lo, hi) = render_3d::life::mug_bounds(&self.room);
                if render_3d::ray_box(origin, dir, lo, hi).is_some() {
                    self.tea_poured = Instant::now();
                    self.set_status("A fresh cup of tea.");
                    return;
                }
                // A recent book on the shelf: take it down and open it.
                if let Some(i) = self.shelf_hover {
                    if let Some((path, _, _)) = self.shelf.get(i).cloned() {
                        let current = self.reader.as_ref().map(|r| r.info.path.clone());
                        if current.as_deref() != Some(path.as_path()) {
                            self.open_book(&path);
                        }
                        if self.camera.mode() == CameraMode::LookAround {
                            self.camera.toggle_look_around();
                        }
                        return;
                    }
                }
                // A shut book: lift the cover.
                if let Some(r) = &self.reader {
                    if !r.cover.is_open() {
                        let ext = r.geometry().cover_half_extents();
                        let on_book = self
                            .pick(self.pointer.pos)
                            .is_some_and(|(p, _, _)| p.x.abs() <= ext.x && p.y.abs() <= ext.y);
                        if on_book {
                            self.pointer.cover_press = Some(self.pointer.pos);
                            return;
                        }
                    }
                }
                // Highlighter (or Shift+drag): select text instead of turning the page.
                if self.highlighter || self.modifiers.shift_key() {
                    if let Some((page, i)) = self.char_at(self.pointer.pos) {
                        self.selection = Some(crate::annotations::Selection {
                            page,
                            anchor: i,
                            head: i,
                        });
                        return;
                    }
                }
                // Clicking a sticky note opens the page's note.
                if let Some((page, u, v)) = self.page_at(self.pointer.pos) {
                    let has_note = self
                        .reader
                        .as_ref()
                        .is_some_and(|r| r.notes.iter().any(|(p, _)| *p == page));
                    if has_note && crate::annotations::is_on_sticky(u, v) {
                        self.hud.show_note(page);
                        return;
                    }
                }
                let (side, grab_v) = self
                    .pick(self.pointer.pos)
                    .map(|(_, s, v)| (s, v))
                    .unwrap_or((None, 0.5));
                self.pointer.press = Some(Press {
                    at: self.pointer.pos,
                    side,
                    grab_v,
                    dragging: false,
                    samples: Vec::new(),
                });
            }
            (MouseButton::Left, ElementState::Released) => {
                if self.pointer.cover_press.take().is_some() {
                    if let Some(r) = &mut self.reader {
                        if r.cover.dragging {
                            r.cover.release();
                        } else {
                            r.cover.open();
                        }
                        if r.cover.target == 0.0 {
                            self.audio.play(audio::Sfx::PageTurn);
                        }
                    }
                    return;
                }
                if self.selection.is_some() {
                    self.finish_selection();
                    return;
                }
                let Some(press) = self.pointer.press.take() else {
                    return;
                };
                let Some(r) = &mut self.reader else { return };
                if press.dragging {
                    r.turner.release(flick_velocity(&press.samples));
                } else if let Some(dir) = press.side {
                    // Plain click on a page flips it.
                    r.turner.flip(dir);
                }
            }
            (MouseButton::Middle, ElementState::Pressed) => {
                self.pointer.pan_last = Some(self.pointer.pos)
            }
            (MouseButton::Middle, ElementState::Released) => self.pointer.pan_last = None,
            (MouseButton::Right, ElementState::Pressed) => {
                self.pointer.rotate_last = Some(self.pointer.pos)
            }
            (MouseButton::Right, ElementState::Released) => self.pointer.rotate_last = None,
            _ => {}
        }
    }

    fn on_cursor_moved(&mut self, pos: Vec2) {
        self.pointer.pos = pos;
        if let Some(last) = self.pointer.pan_last {
            self.camera.pan_pixels(pos - last);
            self.pointer.pan_last = Some(pos);
        }
        if let Some(last) = self.pointer.rotate_last {
            self.camera.rotate_pixels(pos - last);
            self.pointer.rotate_last = Some(pos);
        }
        // Spine under the pointer (the shelf is behind the reader, so mostly when looking
        // around).
        let (origin, dir) = self.camera.ray(pos);
        let boxes = render_3d::shelf_boxes(
            &self.room,
            &self.shelf.iter().map(|(_, _, b)| *b).collect::<Vec<_>>(),
        );
        self.shelf_hover = boxes
            .iter()
            .enumerate()
            .filter_map(|(i, (min, max))| {
                render_3d::ray_box(origin, dir, *min, *max).map(|t| (i, t))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i);
        if let Some(at) = self.pointer.cover_press {
            let world = self.pick(pos).map(|(p, _, _)| p);
            if let (Some(r), Some(w)) = (&mut self.reader, world) {
                if r.cover.dragging || at.distance(pos) > 6.0 {
                    let reach = r.geometry().cover_half_extents().x;
                    r.cover.drag_to(w.x, reach);
                }
            }
            return;
        }
        if let Some(sel) = self.selection {
            let head = self.uv_on_page(pos, sel.page).and_then(|(u, v)| {
                let t = self.reader.as_ref()?.text.get(&sel.page)?;
                t.char_closest(u, v)
            });
            if let Some(head) = head {
                self.selection = Some(crate::annotations::Selection { head, ..sel });
            }
            return;
        }
        let world = self.pick(pos).map(|(p, _, _)| p);
        let (Some(press), Some(r)) = (&mut self.pointer.press, &mut self.reader) else {
            return;
        };
        if !press.dragging && press.at.distance(pos) > 6.0 {
            if let Some(side) = press.side {
                press.dragging = r.turner.begin_drag(side, press.grab_v);
            }
        }
        if press.dragging {
            if let Some(w) = world {
                r.turner.drag_to(w.x, &r.geometry());
                press.samples.push((Instant::now(), w.x));
                if press.samples.len() > 8 {
                    press.samples.remove(0);
                }
            }
        }
    }

    fn on_wheel(&mut self, delta: MouseScrollDelta) {
        let lines = match delta {
            MouseScrollDelta::LineDelta(_, y) => y,
            MouseScrollDelta::PixelDelta(p) => p.y as f32 / 60.0,
        };
        if self.modifiers.control_key() {
            self.camera.zoom_at(0.88f32.powf(lines), self.pointer.pos);
            return;
        }
        self.pointer.scroll_accum += lines;
        while self.pointer.scroll_accum >= 1.0 {
            self.pointer.scroll_accum -= 1.0;
            self.flip(TurnDir::Backward);
        }
        while self.pointer.scroll_accum <= -1.0 {
            self.pointer.scroll_accum += 1.0;
            self.flip(TurnDir::Forward);
        }
    }

    // ------------------------------------------------------------------ frame

    fn is_animating(&self) -> bool {
        self.reader.as_ref().is_some_and(|r| {
            !r.turner.is_idle() || r.cover.dragging || r.cover.angle != r.cover.target
        }) || !self.camera.is_settled()
            || self.loading_pages > 0
    }

    fn redraw(&mut self) {
        let now = Instant::now();
        let raw_dt = (now - self.last_frame).as_secs_f32();
        let dt = raw_dt.min(0.1);
        self.last_frame = now;
        // Only back-to-back frames (while animating) say anything about speed.
        if self.animating_last_frame {
            if let Some(g) = &mut self.gfx {
                if let Some(level) = g.governor.record_frame(raw_dt) {
                    log::info!(
                        "frames are slow; lowering graphics quality to {}",
                        level.label()
                    );
                }
            }
        }
        self.frame_ms = self.frame_ms * 0.9 + dt * 1000.0 * 0.1;

        self.handle_pdf_events();

        // Advance animations.
        if let Some(r) = &mut self.reader {
            r.update_cover(dt);
            if r.turner.update(dt).is_some_and(|s| s.turned) {
                self.hud.on_spread_changed();
                self.tracker.page_turned(2);
                if let Err(e) = self.library.set_progress(r.book_id, r.progress_page()) {
                    log::warn!("saving progress failed: {e}");
                }
            }
        }
        self.camera.update(dt);
        let book_id = self.reader.as_ref().map(|r| r.book_id);
        self.tracker
            .tick(&self.library, book_id, self.window_focused, raw_dt as f64);
        if let Some(ev) = self.focus.tick(raw_dt) {
            self.on_focus_event(ev);
        }
        self.env.dim = self.focus.break_mix;
        self.purr = (self.purr - dt / 4.5).max(0.0);
        self.drive_speech();
        self.refresh_stats();
        self.env.set_clock_hour(crate::room_settings::local_hour());
        let southern = self.live.enabled && self.live.report.as_ref().is_some_and(|r| r.southern);
        self.env.calendar_season = crate::room_settings::calendar_season(southern);
        let lighting_busy = self.env.update(dt);
        // Sound follows the room and the book.
        self.audio.set_ambience(crate::sounds::with_break(
            crate::sounds::ambience(&self.env),
            &self.env,
            self.focus.break_mix,
        ));
        crate::sounds::thunder(&mut self.env, &self.audio);
        self.page_sounds
            .update(self.reader.as_ref().map(|r| &r.turner), &self.audio);
        if let Some((_, at)) = &self.status {
            if at.elapsed() > Duration::from_secs(8) && self.pending_open.is_none() {
                self.status = None;
            }
        }

        self.rebuild_marks();
        let tea_heat = self.tea_heat();
        let Some(g) = &mut self.gfx else { return };
        let (w, h) = g.gpu.size();
        self.camera.set_viewport(Vec2::new(w as f32, h as f32));

        // Ask the PDF engine for whatever the current view needs.
        if let Some(r) = &mut self.reader {
            let max_tex = g.gpu.device.limits().max_texture_dimension_2d;
            let tier = r.wanted_tier(&self.camera, max_tex);
            self.loading_pages = r.schedule(&self.engine, g.book.textures(), tier);
        } else {
            self.loading_pages = 0;
        }

        // ---- HUD
        let raw = g.egui_state.take_egui_input(&g.window);
        let (gpu_pages, gpu_bytes) = g.book.textures().stats();
        let (ram_pages, ram_bytes) = self.engine.cache_stats();
        let diagnostics = format!(
            "{} · {:.1} ms/frame · GPU cache {} pages / {} MiB · RAM cache {} pages / {} MiB\nSound: {}",
            g.gpu.adapter_info.name,
            self.frame_ms,
            gpu_pages,
            gpu_bytes >> 20,
            ram_pages,
            ram_bytes >> 20,
            self.audio.summary()
        );
        let book_view = self.reader.as_ref().map(|r| {
            let (left, right) = r.visible_pages();
            BookView {
                title: &r.info.title,
                page_count: r.info.page_count,
                left,
                right,
                toc: &r.toc,
                bookmarks: &r.bookmarks,
                notes: &r.notes,
                bookmarked: r.is_bookmarked(),
                loading_pages: self.loading_pages,
                reading: ui_hud::ReadingView {
                    highlights: &r.highlight_items,
                    search_query: &r.search_query,
                    search_hits: &r.search_items,
                    search_current: r.search_current,
                    text_pages: r.text_coverage(),
                    highlighter: self.highlighter,
                    pen_color: self.pen_color,
                },
            }
        });
        let night = self.env.params().room_brightness() < 0.12;
        let glass_mode = self.prefs.glass_mode(g.governor.level());
        let auto_level = g.governor.level().label();
        let model = HudModel {
            book: book_view,
            recent: &self.recent,
            night,
            status: self.status.as_ref().map(|(s, _)| s.as_str()),
            diagnostics: &diagnostics,
            update: UpdateView {
                version: &self.updates.version_label,
                status: &self.updates.status_text,
                ready: self.updates.ready(),
                has_token: self.updates.has_token,
                needs_token: matches!(self.updates.status, updater::UpdateStatus::NeedsToken),
                enabled: self.updates.enabled(),
            },
            room: crate::room_settings::to_controls(&self.env.settings),
            weathers: &self.weather_names,
            sky_hour: self.env.hour(),
            look_around: self.camera.mode() == CameraMode::LookAround,
            sound: SoundView {
                available: self.audio.is_available(),
                muted: self.audio.muted(),
                volume: self.audio.volume(),
                radio: audio::Station::ALL
                    .iter()
                    .position(|s| *s == self.radio.0)
                    .unwrap_or(0),
                radio_volume: self.radio.1,
            },
            settings: ui_hud::SettingsView {
                quality: self.prefs.quality_index(),
                auto_level,
                glass: self.prefs.glass,
                ui_scale: self.prefs.ui_scale,
                high_contrast: self.prefs.high_contrast,
                frame_ms: g.governor.average_frame_ms(),
            },
            glass_active: glass_mode != render_3d::GlassMode::Off,
            live_weather: ui_hud::LiveWeatherView {
                enabled: self.live.enabled,
                city: &self.live.city,
                status: &self.live.status,
            },
            pointer_label: self
                .shelf_hover
                .and_then(|i| self.shelf.get(i))
                .map(|(_, title, _)| title.as_str()),
            study: ui_hud::StudyView {
                focus: ui_hud::FocusView {
                    phase: match self.focus.phase {
                        crate::study::Phase::Idle => ui_hud::FocusPhase::Idle,
                        crate::study::Phase::Focus => ui_hud::FocusPhase::Focus,
                        crate::study::Phase::Break { long: false } => {
                            ui_hud::FocusPhase::ShortBreak
                        }
                        crate::study::Phase::Break { long: true } => ui_hud::FocusPhase::LongBreak,
                    },
                    remaining_secs: self.focus.remaining_secs(),
                    paused: self.focus.paused(),
                    focus_minutes: self.focus.focus_minutes,
                    break_minutes: self.focus.break_minutes,
                    finished_today: self.focus.finished_today,
                },
                stats: ui_hud::StatsView {
                    today_secs: self.tracker.today_seconds(),
                    streak_days: self.stats.streak,
                    week: &self.stats.week,
                    total_secs: self.stats.total.seconds,
                    total_pages: self.stats.total.pages,
                    book_secs: self.stats.book.map(|b| b.seconds),
                    book_pages: self.stats.book.map(|b| b.pages),
                },
                cards_due: self.stats.cards_due,
                card: self.review.current().map(|c| ui_hud::CardView {
                    front: &self.review.front,
                    back: &c.text,
                    note: &c.note,
                    source: &c.book_title,
                    page: c.page,
                    left_in_session: self.review.queue.len(),
                }),
                reviewed: self.review.reviewed,
                reviewing: self.review.current().is_some(),
                speech_available: crate::speech::Speaker::is_available(),
                speaking: self.read_aloud,
                speech_rate: self.speaker.rate,
            },
        };
        let hud = &mut self.hud;
        let mut actions = Vec::new();
        let full_output = g.egui_ctx.run_ui(raw, |ui| actions = hud.ui(ui, &model));
        g.egui_state
            .handle_platform_output(&g.window, full_output.platform_output);
        g.egui_textures.append(full_output.textures_delta);
        let egui_wants_repaint = full_output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .is_some_and(|v| v.repaint_delay.is_zero());

        // ---- Draw
        let acquired = g.gpu.acquire();
        let skipped = matches!(acquired, Frame::Skip);
        if let Frame::Ready(frame) = acquired {
            // UI draws to the swap-chain's own format; the book through an sRGB view.
            let view = frame
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            let scene_view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
                format: Some(g.gpu.scene_format),
                ..Default::default()
            });
            let mut encoder =
                g.gpu
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("frame"),
                    });

            // With no book open, a blank notebook lies open on the desk.
            let (geometry, (left, right, turning)) = match &self.reader {
                Some(r) => (r.geometry(), r.slots()),
                None => (
                    BookGeometry::new(0.75, 60, 0.5),
                    (PageSlot::Blank, PageSlot::Blank, None),
                ),
            };
            let ribbons = match &self.reader {
                Some(r) if r.cover.is_open() => {
                    let (l, rt) = r.visible_pages();
                    crate::bookobj::ribbons(&r.bookmarks, l, rt, r.info.page_count)
                }
                _ => Vec::new(),
            };
            let shelf_books: Vec<render_3d::ShelfBook> =
                self.shelf.iter().map(|(_, _, b)| *b).collect();
            let scene = BookScene {
                marks: &self.page_marks,
                camera: &self.camera,
                env: self.env.params(),
                room: &self.room,
                geometry,
                left,
                right,
                turning,
                cover_angle: self.reader.as_ref().map_or(0.0, |r| r.cover.angle),
                cover_color: self.reader.as_ref().and_then(|r| r.cover_color),
                cover_art: self.reader.as_ref().map(|_| 0),
                wear: self
                    .stats
                    .book
                    .map_or(0.0, |b| crate::bookobj::wear(b.seconds)),
                ribbons: &ribbons,
                shelf: &shelf_books,
                cat: self.env.settings.cat.then_some(self.purr),
                steam: if g.governor.level() == render_3d::QualityLevel::Low {
                    0.0
                } else {
                    tea_heat
                },
            };
            // Quality level → anti-aliasing, shader detail and render scale.
            let level = g.governor.level();
            g.book.set_msaa(level.msaa());
            g.book.set_detail(level.shader_detail());
            let (target, target_size) =
                g.compositor
                    .scene_target(&g.gpu.device, (w, h), level.render_scale());
            g.book.render(
                &g.gpu.device,
                &g.gpu.queue,
                &mut encoder,
                target,
                target_size,
                &scene,
            );

            // Scene to the window, then liquid glass behind each HUD panel.
            let ppp = full_output.pixels_per_point;
            let panels: Vec<GlassPanel> = self
                .hud
                .panel_rects
                .iter()
                .map(|r| GlassPanel {
                    rect: [r.min.x * ppp, r.min.y * ppp, r.max.x * ppp, r.max.y * ppp],
                    radius: ui_hud::PANEL_RADIUS * ppp,
                    dark: night,
                    opacity: 1.0,
                })
                .collect();
            g.compositor.finish(
                &g.gpu.device,
                &g.gpu.queue,
                &mut encoder,
                &scene_view,
                &panels,
                glass_mode,
                ppp,
            );

            let jobs = g.egui_ctx.tessellate(full_output.shapes, ppp);
            let mut textures = std::mem::take(&mut g.egui_textures);
            for (id, deltas) in textures.set.drain() {
                for delta in deltas {
                    g.egui_renderer
                        .update_texture(&g.gpu.device, &g.gpu.queue, id, &delta);
                }
            }
            let screen = egui_wgpu::ScreenDescriptor {
                size_in_pixels: [w, h],
                pixels_per_point: ppp,
            };
            let extra = g.egui_renderer.update_buffers(
                &g.gpu.device,
                &g.gpu.queue,
                &mut encoder,
                &jobs,
                &screen,
            );
            {
                let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("egui"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                g.egui_renderer
                    .render(&mut pass.forget_lifetime(), &jobs, &screen);
            }
            g.gpu
                .queue
                .submit(extra.into_iter().chain([encoder.finish()]));
            g.window.pre_present_notify();
            g.gpu.queue.present(frame);
            self.frames_presented += 1;
            if self.frames_presented == 1 {
                log::info!("first frame presented ({}x{})", w, h);
            }
            for id in std::mem::take(&mut textures.free) {
                g.egui_renderer.free_texture(&id);
            }
        }

        for a in actions {
            self.apply(a);
        }

        let animating = self.is_animating() || lighting_busy || egui_wants_repaint;
        self.animating_last_frame = animating;
        if skipped {
            // Minimised, covered, or the screen buffer was just rebuilt (e.g. after
            // switching back to the app): try again shortly rather than wait for input.
            self.next_frame_at = Some(now + Duration::from_millis(150));
            return;
        }
        if animating {
            if let Some(g) = &self.gfx {
                match g.governor.level().frame_interval() {
                    // Low quality caps the frame rate: wake up for the next frame later.
                    Some(interval) => self.next_frame_at = Some(now + interval),
                    None => g.window.request_redraw(),
                }
            }
        }
    }
}

/// 64×64 RGBA app icon (generated by assets/make_art.py) for the title bar / taskbar.
fn window_icon() -> Option<winit::window::Icon> {
    const RGBA: &[u8] = include_bytes!("../../../assets/icon-64.rgba");
    winit::window::Icon::from_rgba(RGBA.to_vec(), 64, 64).ok()
}

/// World-x velocity over the last ~100 ms of a drag.
fn flick_velocity(samples: &[(Instant, f32)]) -> f32 {
    let Some(&(t1, x1)) = samples.last() else {
        return 0.0;
    };
    let Some(&(t0, x0)) = samples
        .iter()
        .find(|(t, _)| t1.duration_since(*t) < Duration::from_millis(100))
    else {
        return 0.0;
    };
    let dt = t1.duration_since(t0).as_secs_f32();
    if dt < 1e-3 {
        0.0
    } else {
        (x1 - x0) / dt
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        // Always start as a normal window that fits on the screen, centred: never
        // fullscreen or maximised, and never larger than the monitor.
        let mut attrs = Window::default_attributes()
            .with_title("Bookify")
            .with_maximized(false)
            .with_fullscreen(None)
            .with_min_inner_size(winit::dpi::LogicalSize::new(
                crate::window_size::MIN.0,
                crate::window_size::MIN.1,
            ))
            .with_window_icon(window_icon());
        let monitor = event_loop
            .primary_monitor()
            .or_else(|| event_loop.available_monitors().next());
        let monitors: Vec<crate::prefs::MonitorRect> = event_loop
            .available_monitors()
            .map(|m| {
                (
                    (m.position().x, m.position().y),
                    (m.size().width, m.size().height),
                )
            })
            .collect();
        let saved =
            crate::prefs::WindowPlacement::load(&self.library).filter(|p| p.fits_on(&monitors));
        if let Some(p) = saved {
            // Where the window was last time (only if it still fits on a connected screen).
            attrs = attrs
                .with_inner_size(winit::dpi::PhysicalSize::new(p.width, p.height))
                .with_position(winit::dpi::PhysicalPosition::new(p.x, p.y))
                .with_maximized(p.maximized);
        } else if let Some(m) = monitor {
            let (size, pos) = crate::window_size::fit(
                (m.size().width, m.size().height),
                (m.position().x, m.position().y),
                m.scale_factor(),
            );
            attrs = attrs
                .with_inner_size(winit::dpi::PhysicalSize::new(size.0, size.1))
                .with_position(winit::dpi::PhysicalPosition::new(pos.0, pos.1));
        } else {
            attrs = attrs.with_inner_size(winit::dpi::LogicalSize::new(1100.0, 700.0));
        }
        log::info!("creating window");
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));
        log::info!(
            "window created: {:?} at scale {}",
            window.inner_size(),
            window.scale_factor()
        );

        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle_from_env(
                Box::new(event_loop.owned_display_handle()),
            ));
        let gpu = match Gpu::new(&instance, window.clone()) {
            Ok(gpu) => gpu,
            Err(e) => {
                log::error!("{e:#}");
                rfd::MessageDialog::new()
                    .set_title("Bookify")
                    .set_description(format!("Could not initialise graphics:\n{e:#}"))
                    .show();
                event_loop.exit();
                return;
            }
        };

        let book = BookRenderer::new(
            &gpu.device,
            &gpu.queue,
            gpu.scene_format,
            gpu.msaa_samples,
            512 << 20,
        );
        let compositor = Compositor::new(&gpu.device, gpu.scene_format);
        let gpu_class = match gpu.adapter_info.device_type {
            wgpu::DeviceType::DiscreteGpu => GpuClass::Discrete,
            wgpu::DeviceType::IntegratedGpu => GpuClass::Integrated,
            wgpu::DeviceType::Cpu => GpuClass::Software,
            _ => GpuClass::Unknown,
        };
        let governor = QualityGovernor::new(self.prefs.quality, gpu_class);
        log::info!(
            "graphics: {:?} GPU, quality {:?} → {}",
            gpu_class,
            self.prefs.quality,
            governor.level().label()
        );
        let egui_ctx = egui::Context::default();
        egui_ctx.set_zoom_factor(self.prefs.ui_scale);
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(gpu.device.limits().max_texture_dimension_2d as usize),
        );
        let egui_renderer = egui_wgpu::Renderer::new(
            &gpu.device,
            gpu.config.format,
            egui_wgpu::RendererOptions::default(),
        );

        let size = window.inner_size();
        self.camera
            .set_viewport(Vec2::new(size.width as f32, size.height as f32));
        self.gfx = Some(Graphics {
            window,
            gpu,
            book,
            egui_ctx,
            egui_state,
            egui_renderer,
            egui_textures: Default::default(),
            compositor,
            governor,
        });
        self.frame_camera();
        self.camera.snap();
        self.last_frame = Instant::now();
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::PdfWake => {
                if let Some(g) = &self.gfx {
                    g.window.request_redraw();
                }
            }
            UserEvent::LiveWeather(result) => {
                self.live.in_flight = false;
                self.live.next_fetch = Some(Instant::now() + crate::live_weather::REFRESH);
                match result {
                    Ok(report) => {
                        self.live.status = report.summary();
                        if self.live.enabled {
                            self.env.settings.weather = report.weather;
                        }
                        self.live.report = Some(report);
                    }
                    Err(e) => {
                        self.live.status = format!("Couldn't get the weather: {e}");
                        // Try again sooner after a failure.
                        self.live.next_fetch = Some(Instant::now() + Duration::from_secs(120));
                    }
                }
                if let Some(g) = &self.gfx {
                    g.window.request_redraw();
                }
            }
            UserEvent::Update(status) => {
                log::info!("update: {status:?}");
                self.updates.set(status);
                if let Some(g) = &self.gfx {
                    g.window.request_redraw();
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(g) = &mut self.gfx else { return };
        let response = g.egui_state.on_window_event(&g.window, &event);
        if response.repaint {
            g.window.request_redraw();
        }
        // Is the pointer on the HUD? Use where it is *now*: egui's own answer is from the
        // last frame, so a quick click right after leaving a button would be lost.
        let ppp = g.egui_ctx.pixels_per_point();
        let pos = match &event {
            WindowEvent::CursorMoved { position, .. } => {
                Vec2::new(position.x as f32, position.y as f32)
            }
            _ => self.pointer.pos,
        };
        let egui_pointer = g.egui_ctx.egui_is_using_pointer()
            || g.egui_ctx
                .layer_id_at(egui::pos2(pos.x / ppp, pos.y / ppp))
                .is_some_and(|l| l.order != egui::Order::Background);
        let egui_keyboard = g.egui_ctx.egui_wants_keyboard_input();
        let window = g.window.clone();
        if matches!(
            event,
            WindowEvent::KeyboardInput { .. }
                | WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
        ) {
            self.tracker.activity();
        }

        match event {
            WindowEvent::CloseRequested => {
                self.save_progress();
                self.save_window_placement();
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                g.gpu.resize(size.width, size.height);
                self.camera.set_viewport(Vec2::new(
                    size.width.max(1) as f32,
                    size.height.max(1) as f32,
                ));
                window.request_redraw();
            }
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::Focused(f) => {
                self.window_focused = f;
                if f {
                    self.tracker.activity();
                }
            }
            WindowEvent::DroppedFile(path) => {
                if pdf_loader::is_supported(&path) {
                    self.open_book(&path);
                }
            }
            WindowEvent::KeyboardInput { event, .. } if !egui_keyboard && !response.consumed => {
                self.on_key(&event);
                window.request_redraw();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.on_cursor_moved(Vec2::new(position.x as f32, position.y as f32));
                if self.pointer.press.is_some()
                    || self.pointer.pan_last.is_some()
                    || self.pointer.rotate_last.is_some()
                {
                    window.request_redraw();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                // Releases always go to the book so a drag that ends over the HUD still finishes.
                if state == ElementState::Released || !egui_pointer {
                    self.on_mouse_button(button, state);
                    window.request_redraw();
                }
            }
            WindowEvent::MouseWheel { delta, .. } if !egui_pointer => {
                self.on_wheel(delta);
                window.request_redraw();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.exit_requested {
            event_loop.exit();
            return;
        }
        self.poll_live_weather();
        // Capped frame rate: wait until the next frame is due.
        if let Some(at) = self.next_frame_at {
            if Instant::now() >= at {
                self.next_frame_at = None;
                if let Some(g) = &self.gfx {
                    g.window.request_redraw();
                }
            } else {
                event_loop.set_control_flow(ControlFlow::WaitUntil(at));
                return;
            }
        }
        // Clocks (focus timer, read aloud, reading time) need a frame about once a second.
        let life = self.life_animating();
        if self.focus.is_running() || self.read_aloud || self.reader.is_some() || life {
            let fast = (self.focus.break_mix > 0.002 && self.focus.break_mix < 0.998)
                || life
                || self.purr > 0.0;
            let at = self.last_frame + Duration::from_millis(if fast { 66 } else { 1000 });
            if Instant::now() >= at {
                if let Some(g) = &self.gfx {
                    g.window.request_redraw();
                }
            } else {
                event_loop.set_control_flow(ControlFlow::WaitUntil(at));
                return;
            }
        }
        // Sleep until the next input / PDF result; animations re-request redraws themselves.
        event_loop.set_control_flow(ControlFlow::Wait);
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.save_progress();
        self.tracker.flush(&self.library);
        self.focus.save(&self.library);
        self.speaker.stop();
    }
}
