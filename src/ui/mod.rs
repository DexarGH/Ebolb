//! Menu layout, status and config hand-off.
//!
//! The window backend lives in [`crate::ingame_ui`]; this module keeps the
//! immediate-mode layout, the shared status, and the pending-config channel
//! used by the runtime.
//!
//! Set `VIBEKILL_NO_UI=1` to start the runtime without the menu (automated
//! builds, headless tests).

pub(crate) mod draw;
pub(crate) mod font;
pub(crate) mod menu;
pub(crate) mod x11;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::config::{AimHotkey, Config};

/// Live values shown on the Status tab.
#[derive(Clone, Debug, Default)]
pub struct UiStatus {
    pub hooked: bool,
    pub in_game: bool,
    pub players: usize,
    pub player_boxes: usize,
    pub model_glow: usize,
    pub outline_glow: usize,
    pub bomb_seconds: Option<f32>,
    pub plant_seconds: Option<f32>,
    pub ticks: u64,
}

static STATUS: Mutex<UiStatus> = Mutex::new(UiStatus {
    hooked: false,
    in_game: false,
    players: 0,
    player_boxes: 0,
    model_glow: 0,
    outline_glow: 0,
    bomb_seconds: None,
    plant_seconds: None,
    ticks: 0,
});
static PENDING_CONFIG: Mutex<Option<Config>> = Mutex::new(None);
static PENDING_HOTKEY: Mutex<Option<AimHotkey>> = Mutex::new(None);
/// Real screen resolution, published by the overlay window once it is open.
/// ESP used to project with `esp.screen_width/height` from the config, which
/// put the boxes in the wrong place on any other resolution.
static SCREEN_SIZE: Mutex<Option<(u32, u32)>> = Mutex::new(None);

pub fn publish_screen_size(width: u32, height: u32) {
    if let Ok(mut guard) = SCREEN_SIZE.lock() {
        *guard = Some((width, height));
    }
}

pub fn screen_size() -> Option<(u32, u32)> {
    SCREEN_SIZE.lock().ok().and_then(|guard| *guard)
}

/// Publishes one frame of runtime data for the Status tab.
pub fn publish_status(status: UiStatus) {
    if let Ok(mut guard) = STATUS.lock() {
        *guard = status;
    }
}

/// Config edited in the menu, consumed once by the runtime.
pub fn take_pending_config() -> Option<Config> {
    PENDING_CONFIG
        .lock()
        .ok()
        .and_then(|mut guard| guard.take())
}

pub fn submit_bound_hotkey(hotkey: AimHotkey) {
    if let Ok(mut guard) = PENDING_HOTKEY.lock() {
        *guard = Some(hotkey);
    }
}

pub fn take_bound_hotkey() -> Option<AimHotkey> {
    PENDING_HOTKEY.lock().ok().and_then(|mut guard| guard.take())
}

pub(crate) fn submit_config(config: &Config) {
    if let Ok(mut guard) = PENDING_CONFIG.lock() {
        *guard = Some(config.clone());
    }
}

pub fn config_display() -> String {
    match crate::paths::config_file() {
        Some(path) => path.display().to_string(),
        None => "in memory".to_owned(),
    }
}

fn log_display() -> String {
    match crate::paths::log_file() {
        Some(path) => path.display().to_string(),
        None => "unavailable".to_owned(),
    }
}

pub(crate) fn current_status() -> UiStatus {
    STATUS
        .lock()
        .ok()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}

pub(crate) fn read_config(path: Option<&Path>) -> Config {
    path.and_then(|path| Config::load(path).ok())
        .map(|(config, _)| config)
        .unwrap_or_default()
}

/// Kept for the status tab and for callers that want the config path.
pub fn config_path() -> Option<PathBuf> {
    crate::paths::config_file()
}
