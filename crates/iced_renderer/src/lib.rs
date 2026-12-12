//! Software-only selection from iced-rs/iced@9458967963411b0, renderer/src/lib.rs.

pub use iced_graphics as graphics;
pub use iced_graphics::core;
#[cfg(feature = "geometry")]
pub use iced_graphics::geometry;
pub use iced_tiny_skia::{Renderer, window::Compositor};
