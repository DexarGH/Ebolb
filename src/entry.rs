//! Library entry points.
//!
//! The shared object is loaded with `LD_PRELOAD`; a `.init_array` constructor
//! starts the runtime. The entry point is disabled under `cfg(test)` so
//! `cargo test` never touches the game, and skipped in the standalone tools
//! (`ebolb-diag`, `ebolb-dumper`) that link the same library.

/// True inside a standalone tool, which must not start the game runtime.
fn diagnostic_process() -> bool {
    if std::env::var_os("EBOLB_DIAG").is_some() {
        return true;
    }

    std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.file_stem().map(|stem| {
                let stem = stem.to_string_lossy();
                // Cargo's test harness names binaries `ebolb_diag-<hash>`.
                stem.starts_with("ebolb-diag")
                    || stem.starts_with("ebolb_diag")
                    || stem.starts_with("ebolb-dumper")
                    || stem.starts_with("ebolb_dumper")
            })
        })
        .unwrap_or(false)
}

#[cfg(all(target_os = "linux", not(test)))]
mod linux_entry {
    #[used]
    #[link_section = ".init_array"]
    static EBOLB_INIT: extern "C" fn() = ebolb_init;

    extern "C" fn ebolb_init() {
        if !super::diagnostic_process() {
            crate::runtime::start();
        }
    }
}
