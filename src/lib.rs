//! ebolb — a standalone Rust internal for Counter-Strike 2.
//!
//! The crate builds as a Linux shared library that is injected into the game
//! process (LD_PRELOAD). Features publish plain data through
//! [`features::Frame`]; [`ui`] draws the settings menu, the player ESP and the
//! Panorama HUD.
//!
//! See `README.md` for usage and `.ai.readme` for the architecture map.

#![allow(clippy::missing_safety_doc)]
// Several public items exist for the future ImGui overlay and for tests only.
#![allow(dead_code)]

#[cfg(not(target_os = "linux"))]
compile_error!("ebolb is Linux-only; Windows support was removed.");

pub mod config;
pub mod core;
pub mod cs2;
pub mod features;
pub mod game;
pub mod runtime;
pub mod ui;
pub mod world;

// Compatibility re-exports for the standalone tools (`ebolb-diag`, `dumper`).
pub use core::{build, pattern, platform};
pub use world::bvh::*;

mod entry;
