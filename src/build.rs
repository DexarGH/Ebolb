//! Compile-time constants that are shared between the runtime, the config
//! layer and the documentation.

/// Directory created inside the user profile (`$HOME`).
pub const VIBEKILL_DIR_NAME: &str = "VibeKill";

/// Sub-directory of [`VIBEKILL_DIR_NAME`] holding config files.
pub const CONFIG_DIR_NAME: &str = "configs";

/// Name of the default config file.
pub const CONFIG_FILE_NAME: &str = "default.cfg";

/// Name of the log file inside [`VIBEKILL_DIR_NAME`].
pub const LOG_FILE_NAME: &str = "vibekill.log";

/// How often the background loop reads the game state.
pub const TICK_HZ: u64 = 60;

/// Crate version reported in the log.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub const CLIENT_MODULE: &str = "libclient.so";
