//! Osiris — a Rust rewrite of the Osiris CS2 cheat.
//!
//! The crate builds as a shared library that is injected into the game
//! process (LD_PRELOAD on Linux, DLL injection on Windows). It does **not**
//! contain any user interface: the Panorama code of the original project was
//! removed on purpose. Features publish plain data through [`features::Frame`]
//! and an [`overlay::Renderer`] is expected to display it (Dear ImGui will be
//! plugged in there later).
//!
//! See `README.md` for usage and `.ai.readme` for the architecture map.

#![allow(clippy::missing_safety_doc)]
// Several public items exist for the future ImGui overlay and for tests only.
#![allow(dead_code)]

pub mod build;
pub mod config;
pub mod cs2;
pub mod features;
pub mod game;
pub mod hooks;
pub mod logging;
pub mod overlay;
pub mod paths;
pub mod pattern;
pub mod platform;
pub mod render_hook;
pub mod runtime;

mod entry;
