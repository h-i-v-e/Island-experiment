//! Deterministic flags, editable SVG artwork and ship textures.
//!
//! ```
//! use motu_flag::{GenerationRequest, Layout, Role, generate, render};
//!
//! let request = GenerationRequest {
//!     seed: 174208,
//!     country: "Nine Havens".into(),
//!     role: Role::Naval,
//!     ..Default::default()
//! };
//! let design = generate(&request)?;
//! let art = render(&design, Layout::Explorer)?;
//! let svg = art.as_str();
//! let ship_texture = art.png(1440)?;
//! # assert!(svg.starts_with("<svg"));
//! # assert!(ship_texture.starts_with(b"\x89PNG"));
//! # Ok::<(), motu_flag::FlagError>(())
//! ```
mod command;
mod compose;
pub mod generate;
pub mod import;
mod model;
pub mod motifs;
pub mod native;
mod seed_value;
mod shapes;
mod texture;

pub use command::{catalogue, run_command};
pub use compose::{RenderedSvg, render};
pub use generate::{GenerationRequest, Role, Style, generate, shuffle, suggestions, world};
pub use import::import_svg;
pub use model::*;

#[derive(Debug, thiserror::Error)]
pub enum FlagError {
    #[error("{0}")]
    Invalid(String),
    #[error("Invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("PNG encoding failed: {0}")]
    Png(#[from] png::EncodingError),
}

pub type Result<T> = std::result::Result<T, FlagError>;
