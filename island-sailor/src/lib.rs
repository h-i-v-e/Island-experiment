//! Spawnable sailors that share the same mesh and have repeatable appearances.
pub use motu::sailor::SailorAppearance;

#[cfg(feature = "bevy")]
pub mod runtime;
