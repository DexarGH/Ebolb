//! Menu layout, status and config hand-off.
//!
//! The window backend lives in [`crate::ingame_ui`]; this module keeps the
//! immediate-mode layout, the shared status, and the pending-config channel
//! used by the runtime.
//!
//! Set `OSIRIS_NO_UI=1` to start the runtime without the menu (automated
//! builds, headless tests).

pub(crate) mod draw;
mod font;
pub(crate) mod menu;
pub(crate) mod x11;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::config::Config;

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
