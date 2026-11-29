//! Locations of the Osiris directory, config files and logs.

use std::path::PathBuf;

use crate::build;

/// `%APPDATA%/OsirisCS2` on Windows, `$HOME/OsirisCS2` on Linux.
pub fn osiris_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA")?;
    #[cfg(target_os = "linux")]
    let base = std::env::var_os("HOME")?;

    Some(PathBuf::from(base).join(build::OSIRIS_DIR_NAME))
}

pub fn config_dir() -> Option<PathBuf> {
    Some(osiris_dir()?.join(build::CONFIG_DIR_NAME))
}

pub fn config_file() -> Option<PathBuf> {
    Some(config_dir()?.join(build::CONFIG_FILE_NAME))
}

pub fn log_file() -> Option<PathBuf> {
    Some(osiris_dir()?.join(build::LOG_FILE_NAME))
}
