//! VibeKill — a standalone Rust internal for Counter-Strike 2.
//!
//! The crate builds as a Linux shared library that is injected into the game
//! process (LD_PRELOAD). Features publish plain data through
//! [`features::Frame`]; [`overlay`] draws the settings menu and the player ESP
//! with egui, while [`panorama`] keeps the bomb/plant/FOV/debug HUD.
//!
//! See `README.md` for usage and `.ai.readme` for the architecture map.

#![allow(clippy::missing_safety_doc)]
// Several public items exist for the future ImGui overlay and for tests only.
#![allow(dead_code)]

#[cfg(not(target_os = "linux"))]
compile_error!("VibeKill is Linux-only; Windows support was removed.");

pub mod build;
pub mod bvh;
pub mod config;
pub mod parser;

pub use parser::bvh::*;
pub mod cs2;
pub mod features;
pub mod game;
pub mod geometry;
pub mod hooks;
pub mod ingame_ui;
pub mod logging;
pub mod map;
pub mod overlay;
pub mod panorama;
pub mod paths;
pub mod pattern;
pub mod platform;
pub mod render_hook;
pub mod runtime;
pub mod trace;
pub mod ui;
pub mod vpk;

mod entry;
