//! Locations of the ebolb directory, config files and logs.

use std::path::PathBuf;

use crate::core::build;

/// `$HOME/ebolb`.
pub fn ebolb_dir() -> Option<PathBuf> {
    let base = std::env::var_os("HOME")?;

    Some(PathBuf::from(base).join(build::EBOLB_DIR_NAME))
}

/// `$HOME/ebolb/dumps` — world dumps written by the in-game bind.
pub fn dump_dir() -> Option<PathBuf> {
    Some(ebolb_dir()?.join("dumps"))
}

pub fn config_dir() -> Option<PathBuf> {
    Some(ebolb_dir()?.join(build::CONFIG_DIR_NAME))
}

pub fn config_file() -> Option<PathBuf> {
    Some(config_dir()?.join(build::CONFIG_FILE_NAME))
}

pub fn log_file() -> Option<PathBuf> {
    Some(ebolb_dir()?.join(build::LOG_FILE_NAME))
}
