//! VibeKill — a standalone Rust internal for Counter-Strike 2.
//!
//! The crate builds as a Linux shared library that is injected into the game
//! process (LD_PRELOAD). Features publish plain data through
//! [`features::Frame`]; [`ingame_ui`] hosts the menu window, drawn with the
//! in-process software rasterizer (the game's own ImGui is never rendered in
//! the live CS2 build).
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
pub mod geometry;
pub mod map;
pub mod trace;
pub mod vpk;
pub mod cs2;
pub mod features;
pub mod game;
pub mod hooks;
pub mod ingame_ui;
pub mod logging;
pub mod overlay;
pub mod overlay_window;
pub mod panorama;
pub mod paths;
pub mod pattern;
pub mod platform;
pub mod render_hook;
pub mod runtime;
pub mod ui;

mod entry;
