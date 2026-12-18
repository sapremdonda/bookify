//! `render_3d` — draws the open book with `wgpu`.
//!
//! * [`geometry`]: page stacks with a gutter dip, cover boards, desk, and the
//!   length-preserving page-curl deformation of the turning sheet.
//! * [`page_turn`]: the drag / flick / click / keyboard turn state machine.
//! * [`camera`]: smoothed pan + cursor-anchored zoom, picking on the book plane.
//! * [`lighting`]: "warm paper" and "night" presets with animated transitions.
//! * [`texture_cache`]: LRU of page textures (with mipmaps) resident on the GPU.
//! * [`renderer`]: pipeline, buffers and the per-frame draw.

pub mod camera;
pub mod geometry;
pub mod lighting;
pub mod page_turn;
pub mod renderer;
pub mod texture_cache;

pub use camera::Camera;
pub use geometry::{BookGeometry, CurlParams, Side, TurnDir};
pub use lighting::{LightingMode, LightingParams, LightingState};
pub use page_turn::{ActiveTurn, PageTurner, TurnSettled};
pub use renderer::{BookRenderer, BookScene, PageSlot, TurningSheet};
pub use texture_cache::TextureCache;
