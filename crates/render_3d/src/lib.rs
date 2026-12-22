//! `render_3d` — draws the open book with `wgpu`.
//!
//! * [`geometry`]: page stacks with a gutter dip, cover boards, desk, and the
//!   length-preserving page-curl deformation of the turning sheet.
//! * [`page_turn`]: the drag / flick / click / keyboard turn state machine.
//! * [`camera`]: smoothed pan + cursor-anchored zoom, picking on the book plane.
//! * [`environment`]: time of day, weather, desk lamp and ceiling light (animated).
//! * [`room`]: the study bedroom around the desk (furniture, window, lights).
//! * [`texture_cache`]: LRU of page textures (with mipmaps) resident on the GPU.
//! * [`renderer`]: pipeline, buffers and the per-frame draw.
//! * [`post`]: compositor: scene → window (scaled), blur pyramid and liquid-glass panels.
//! * [`quality`]: Low/Medium/High levels and the Auto governor.

pub mod camera;
pub mod environment;
pub mod geometry;
pub mod life;
pub mod page_turn;
pub mod post;
pub mod props;
pub mod quality;
pub mod renderer;
pub mod room;
pub mod texture_cache;

pub use camera::{Camera, CameraMode};
pub use environment::{
    calendar_season, EnvParams, EnvSettings, Environment, SeasonSetting, Weather,
};
pub use geometry::{BookGeometry, CurlParams, Side, TurnDir};
pub use page_turn::{ActiveTurn, PageTurner, TurnSettled};
pub use post::{Compositor, GlassMode, GlassPanel};
pub use props::{ray_box, shelf_boxes, Ribbon, RibbonPlace, ShelfBook};
pub use quality::{GpuClass, QualityGovernor, QualityLevel, QualitySetting};
pub use renderer::{
    BookRenderer, BookScene, MarkKind, PageMark, PageSlot, TurningSheet, MAX_MARKS,
};
pub use room::{RoomLayout, RoomTheme};
pub use texture_cache::TextureCache;
