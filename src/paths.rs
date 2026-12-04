//! Locations of the VibeKill directory, config files and logs.

use std::path::PathBuf;

use crate::build;

/// `$HOME/VibeKill`.
pub fn vibekill_dir() -> Option<PathBuf> {
    let base = std::env::var_os("HOME")?;

    Some(PathBuf::from(base).join(build::VIBEKILL_DIR_NAME))
}

/// `$HOME/VibeKill/dumps` — world dumps written by the in-game bind.
pub fn dump_dir() -> Option<PathBuf> {
    Some(vibekill_dir()?.join("dumps"))
}

pub fn config_dir() -> Option<PathBuf> {
    Some(vibekill_dir()?.join(build::CONFIG_DIR_NAME))
}

pub fn config_file() -> Option<PathBuf> {
    Some(config_dir()?.join(build::CONFIG_FILE_NAME))
}

pub fn log_file() -> Option<PathBuf> {
    Some(vibekill_dir()?.join(build::LOG_FILE_NAME))
}
