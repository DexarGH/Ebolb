//! Game-thread render hook.
//!
//! Upstream Osiris drives its features from `CViewRender::OnRenderStart`
//! (vtable index 4, see `Hooks/ViewRenderHook.h`). The same hook is installed
//! here with [`VmtHook`], so the world is read on the game's render thread
//! instead of the polling thread. That removes the stale-pointer race the
//! polling fallback has.
//!
//! The `CViewRender` instance is found through the `view_render` global
//! resolved from signatures. The instance changes when a map is loaded, so the
//! runtime re-installs the hook when the pointer changes.
//!
//! Installed hooks are intentionally leaked: the replacement vtable has to
//! outlive the process' use of the object, and unloading happens only when the
//! library is unloaded anyway.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::hooks::VmtHook;
use crate::platform;

/// `CViewRender::OnRenderStart` vtable index (upstream `ViewRenderHook`).
pub const ON_RENDER_START_INDEX: usize = 4;

/// The copied table only needs to cover the hooked index. 16 entries is well
/// below the real `CViewRender` vtable length and keeps the copy cheap.
const VTABLE_ENTRIES: usize = 16;

type OnRenderStart = unsafe extern "system" fn(*mut c_void);

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

/// Reads the current `CViewRender*` from the resolved global variable.
pub fn instance(view_render_address: usize) -> Option<usize> {
    unsafe { platform::read_ptr(view_render_address) }
}

/// Installs the `OnRenderStart` hook on the current `CViewRender` instance.
/// Returns false when the instance or its vtable cannot be read.
///
/// # Safety
///
/// `view_render_address` must be a valid address of a `CViewRender*` global
/// resolved from the client module. The caller must not call this twice for
/// the same instance (the runtime only calls it when the pointer changes).
pub unsafe fn install(view_render_address: usize) -> bool {
    let Some(instance) = instance(view_render_address) else {
        return false;
    };
    let Some(vtable) = platform::read::<usize>(instance) else {
        return false;
    };
    if vtable == 0 {
        return false;
    }

    let mut hook = VmtHook::new(vtable as *mut usize, VTABLE_ENTRIES);
    let Some(original) = hook.hook(ON_RENDER_START_INDEX, on_render_start as *mut c_void) else {
        return false;
    };
    ORIGINAL.store(original as usize, Ordering::SeqCst);

    if !hook.install(instance as *mut *mut usize) {
        return false;
    }

    // Keep the replacement table alive for the rest of the process; dropping
    // the hook would restore the original vtable while the game still runs.
    std::mem::forget(hook);
    true
}

unsafe extern "system" fn on_render_start(this: *mut c_void) {
    // Update features before the game renders so glow/ESP see this frame.
    crate::runtime::on_game_frame();

    let original = ORIGINAL.load(Ordering::SeqCst);
    if original != 0 {
        let original: OnRenderStart = std::mem::transmute(original);
        original(this);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static CALLS: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "system" fn original(_: *mut c_void) {
        CALLS.fetch_add(1, Ordering::SeqCst);
    }

    #[repr(C)]
    struct FakeObject {
        vtable: *mut usize,
    }

    #[test]
    fn installs_replacement_and_chains_original() {
        let original_address = original as *const () as usize;
        let mut table = [original_address; VTABLE_ENTRIES];
        let mut object = FakeObject {
            vtable: table.as_mut_ptr(),
        };

        let mut instance = &mut object as *mut FakeObject as *mut c_void;
        let global = &mut instance as *mut *mut c_void as usize;

        assert!(unsafe { install(global) });
        assert_ne!(object.vtable, table.as_mut_ptr());

        let hook: unsafe extern "system" fn(*mut c_void) =
            unsafe { std::mem::transmute(*object.vtable.add(ON_RENDER_START_INDEX)) };
        unsafe { hook(&mut object as *mut FakeObject as *mut c_void) };

        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    }
}
