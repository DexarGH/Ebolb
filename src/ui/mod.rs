//! Runtime status and config hand-off.
//!
//! The settings UI now lives in the egui overlay ([`crate::ui::egui`]); this
//! module keeps the status snapshot and the pending-config channel used by the
//! runtime.

pub mod egui;
pub mod input;
pub mod panorama;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::config::Config;

/// Live values shown by debug/status consumers.
#[derive(Clone, Debug, Default)]
pub struct UiStatus {
    pub hooked: bool,
    pub in_game: bool,
    pub players: usize,
    pub player_boxes: usize,
    pub chams: usize,
    pub bomb_seconds: Option<f32>,
    pub plant_seconds: Option<f32>,
    pub ticks: u64,
}

static STATUS: Mutex<UiStatus> = Mutex::new(UiStatus {
    hooked: false,
    in_game: false,
    players: 0,
    player_boxes: 0,
    chams: 0,
    bomb_seconds: None,
    plant_seconds: None,
    ticks: 0,
});
static PENDING_CONFIG: Mutex<Option<Config>> = Mutex::new(None);
static PENDING_CONFIG_ACTION: Mutex<Option<ConfigAction>> = Mutex::new(None);

/// A config profile action requested by the settings menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigAction {
    Select(String),
    Create(String),
}

/// Publishes one frame of runtime data for status consumers.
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

/// Config profile action requested by the menu, consumed once by the runtime.
pub fn take_config_action() -> Option<ConfigAction> {
    PENDING_CONFIG_ACTION
        .lock()
        .ok()
        .and_then(|mut guard| guard.take())
}

pub(crate) fn submit_config_action(action: ConfigAction) {
    if let Ok(mut guard) = PENDING_CONFIG_ACTION.lock() {
        *guard = Some(action);
    }
}

pub fn config_display() -> String {
    match crate::core::paths::config_file() {
        Some(path) => path.display().to_string(),
        None => "in memory".to_owned(),
    }
}

fn log_display() -> String {
    match crate::core::paths::log_file() {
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

/// Kept for callers that want the config path.
pub fn config_path() -> Option<PathBuf> {
    crate::core::paths::config_file()
}
