//! Compile-time constants that are shared between the runtime, the config
//! layer and the documentation.

/// Directory created inside the user profile (Linux: `$HOME`, Windows:
/// `%APPDATA%`).
pub const OSIRIS_DIR_NAME: &str = "OsirisCS2";

/// Sub-directory of [`OSIRIS_DIR_NAME`] holding config files.
pub const CONFIG_DIR_NAME: &str = "configs";

/// Name of the default config file.
pub const CONFIG_FILE_NAME: &str = "default.cfg";

/// Name of the log file inside [`OSIRIS_DIR_NAME`].
pub const LOG_FILE_NAME: &str = "osiris.log";

/// How often the background loop reads the game state.
pub const TICK_HZ: u64 = 60;

/// Crate version reported in the log.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(target_os = "linux")]
pub const CLIENT_MODULE: &str = "libclient.so";
#[cfg(windows)]
pub const CLIENT_MODULE: &str = "client.dll";
