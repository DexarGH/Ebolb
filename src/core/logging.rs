//! Minimal logger.
//!
//! A cheat cannot use `println!` reliably: stdout/stderr of the game process
//! usually goes nowhere. Everything is appended to `~/ebolb/ebolb.log`
//! (see [`crate::core::paths::log_file`]) and mirrored to stderr in debug builds.
//! The level can be overridden with the `EBOLB_LOG` environment variable
//! (`error`, `warn`, `info`, `debug`, `trace`).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error = 0,
    Warn = 1,
    Info = 2,
    Debug = 3,
    Trace = 4,
}

impl Level {
    fn tag(self) -> &'static str {
        match self {
            Level::Error => "ERROR",
            Level::Warn => "WARN",
            Level::Info => "INFO",
            Level::Debug => "DEBUG",
            Level::Trace => "TRACE",
        }
    }

    fn parse(value: &str) -> Option<Level> {
        match value.trim().to_ascii_lowercase().as_str() {
            "error" => Some(Level::Error),
            "warn" | "warning" => Some(Level::Warn),
            "info" => Some(Level::Info),
            "debug" => Some(Level::Debug),
            "trace" => Some(Level::Trace),
            _ => None,
        }
    }
}

static LOGGER: OnceLock<Mutex<Option<File>>> = OnceLock::new();
/// Independent append fd for the forced-exit path. Written with `write(2)` so
/// it never touches the allocator or the logger mutex.
static EMERGENCY_FD: AtomicI32 = AtomicI32::new(-1);
static STARTED_AT: OnceLock<Instant> = OnceLock::new();
static MAX_LEVEL: OnceLock<Level> = OnceLock::new();

fn max_level() -> Level {
    *MAX_LEVEL.get_or_init(|| {
        std::env::var("EBOLB_LOG")
            .ok()
            .and_then(|value| Level::parse(&value))
            .unwrap_or(Level::Info)
    })
}

/// Creates the log file (if possible). Safe to call multiple times.
pub fn init() {
    LOGGER.get_or_init(|| {
        let file = crate::core::paths::ebolb_dir().and_then(|dir| {
            let _ = std::fs::create_dir_all(&dir);
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join(crate::core::build::LOG_FILE_NAME))
                .ok()
        });
        if let Some(handle) = file.as_ref() {
            let fd = unsafe { libc::dup(handle.as_raw_fd()) };
            if fd >= 0 {
                EMERGENCY_FD.store(fd, Ordering::Release);
            }
        }
        Mutex::new(file)
    });
    STARTED_AT.get_or_init(Instant::now);
}

/// True when a message at `level` would be written. Use it to skip building
/// expensive diagnostic output.
pub fn enabled(level: Level) -> bool {
    level <= max_level()
}

pub fn log(level: Level, message: impl AsRef<str>) {
    if level > max_level() {
        return;
    }

    init();

    let elapsed = STARTED_AT.get_or_init(Instant::now).elapsed();
    let line = format!(
        "[{:>10.3}] {:<5} {}\n",
        elapsed.as_secs_f64(),
        level.tag(),
        message.as_ref()
    );

    if let Some(lock) = LOGGER.get() {
        if let Ok(mut guard) = lock.lock() {
            if let Some(file) = guard.as_mut() {
                let _ = file.write_all(line.as_bytes());
                let _ = file.flush();
            }
        }
    }

    if cfg!(debug_assertions) {
        // Avoid `eprint!`: stdio's output capture uses a thread-local with a
        // destructor, which would block `dlclose` on a long-lived game thread.
        unsafe {
            libc::write(2, line.as_ptr() as *const libc::c_void, line.len());
        }
    }
}

pub fn error(message: impl AsRef<str>) {
    log(Level::Error, message);
}

pub fn warn(message: impl AsRef<str>) {
    log(Level::Warn, message);
}

/// Appends static byte slices to the pre-opened emergency log fd.
///
/// No allocation, no locks, no `format!`: safe from the forced-exit watchdog
/// even when the game died while holding the allocator or logger lock.
pub fn emergency_bytes(parts: &[&[u8]]) {
    let fd = EMERGENCY_FD.load(Ordering::Acquire);
    if fd < 0 {
        return;
    }
    for part in parts {
        if part.is_empty() {
            continue;
        }
        unsafe {
            libc::write(fd, part.as_ptr() as *const libc::c_void, part.len());
        }
    }
}

pub fn info(message: impl AsRef<str>) {
    log(Level::Info, message);
}

pub fn debug(message: impl AsRef<str>) {
    log(Level::Debug, message);
}

pub fn trace(message: impl AsRef<str>) {
    log(Level::Trace, message);
}
