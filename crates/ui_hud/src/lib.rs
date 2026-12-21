//! `ui_hud` — the immediate-mode overlay drawn on top of the 3D book.
//!
//! The HUD owns no application state. Each frame the app hands it a read-only
//! [`HudModel`] snapshot and gets back a list of [`HudAction`]s to apply. That keeps
//! this crate free of PDF/SQLite/GPU dependencies and trivially testable.

mod hud;

pub use hud::{
    pen_color32, BookView, ExportFormat, HighlightItem, Hud, HudAction, HudModel, ReadingView,
    RecentEntry, RoomControls, SearchItem, SettingsView, SidebarTab, SoundView, TocItem,
    UpdateView, HIGHLIGHT_COLORS, PANEL_RADIUS,
};
