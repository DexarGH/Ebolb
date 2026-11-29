//! Library entry points.
//!
//! * Linux: the shared object is loaded with `LD_PRELOAD`; a `.init_array`
//!   constructor starts the runtime.
//! * Windows: the DLL export `DllMain` starts the runtime on
//!   `DLL_PROCESS_ATTACH` and signals it on `DLL_PROCESS_DETACH`.
//!
//! Both are disabled under `cfg(test)` so `cargo test` never touches the game,
//! and skipped in the `osiris-diag` binary (which links the same library).

/// True inside the diagnostics CLI, which must not start the game runtime.
fn diagnostic_process() -> bool {
    if std::env::var_os("OSIRIS_DIAG").is_some() {
        return true;
    }

    std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.file_stem().map(|stem| {
                let stem = stem.to_string_lossy();
                // Cargo's test harness names the binary `osiris_diag-<hash>`.
                stem.starts_with("osiris-diag") || stem.starts_with("osiris_diag")
            })
        })
        .unwrap_or(false)
}

#[cfg(all(target_os = "linux", not(test)))]
mod linux_entry {
    #[used]
    #[link_section = ".init_array"]
    static OSIRIS_INIT: extern "C" fn() = osiris_init;

    extern "C" fn osiris_init() {
        if !super::diagnostic_process() {
            crate::runtime::start();
        }
    }
}

#[cfg(all(windows, not(test)))]
mod windows_entry {
    const DLL_PROCESS_ATTACH: u32 = 1;
    const DLL_PROCESS_DETACH: u32 = 0;

    #[no_mangle]
    pub extern "system" fn DllMain(
        _module: *mut std::ffi::c_void,
        reason: u32,
        _reserved: *mut std::ffi::c_void,
    ) -> i32 {
        match reason {
            DLL_PROCESS_ATTACH if !super::diagnostic_process() => crate::runtime::start(),
            DLL_PROCESS_DETACH => crate::runtime::stop(),
            _ => {}
        }
        1
    }
}
