//! Game-thread render hook.
//!
//! The upstream C++ internal drives its features from `CViewRender::OnRenderStart`
//! (vtable index 4, see `Hooks/ViewRenderHook.h`). The same hook is installed
//! here with [`VmtHook`], so the world is read on the game's render thread
//! instead of the polling thread. That removes the stale-pointer race the
//! polling fallback has.
//!
//! The `CViewRender` instance is found through the `view_render` global
//! resolved from signatures. The instance changes when a map is loaded, so the
//! runtime re-installs the hook when the pointer changes.
//!
//! The hook patches the `OnRenderStart` slot of the real vtable in place, so
//! every other virtual method of `CViewRender` keeps working. Swapping in a
//! short copy of the table instead made the game jump to address 0.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::core::platform;

/// `CViewRender::OnRenderStart` vtable index (upstream `ViewRenderHook`).
pub const ON_RENDER_START_INDEX: usize = 4;

/// Number of entries the test allocates for its fake table.
const VTABLE_ENTRIES: usize = 16;

type OnRenderStart = unsafe extern "system" fn(*mut c_void);

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// Vtable slot that `install` patched, kept so `uninstall` can restore it.
static ENTRY: AtomicUsize = AtomicUsize::new(0);

/// Reads the current `CViewRender*` from the resolved global variable.
pub fn instance(view_render_address: usize) -> Option<usize> {
    unsafe { platform::read_ptr(view_render_address) }
}

/// Installs the `OnRenderStart` hook on the current `CViewRender` instance.
/// Returns false when the instance or its vtable cannot be read.
///
/// The vtable entry is patched **in place** (the `.data.rel.ro` page is made
/// writable for the single store and restored afterwards). Copying the table
/// and pointing the object at the copy used to truncate it at 16 entries: the
/// game called a virtual method past that point, read a NULL out of our short
/// array and jumped to address 0 (`segfault at 0 ip 0`). Patching one entry
/// keeps every other slot of the real table intact.
///
/// # Safety
///
/// `view_render_address` must be a valid address of a `CViewRender*` global
/// resolved from the client module.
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

    let entry = (vtable as *mut usize).add(ON_RENDER_START_INDEX);
    let Some(original) = platform::read::<usize>(entry as usize) else {
        return false;
    };
    if original == 0 {
        return false;
    }

    let replacement = on_render_start as *mut c_void as usize;
    if original == replacement {
        // A new `CViewRender` instance reuses the table we already patched.
        ENTRY.store(entry as usize, Ordering::SeqCst);
        return true;
    }

    if !platform::protect(
        entry as usize,
        std::mem::size_of::<usize>(),
        platform::Protection::ReadWrite,
    ) {
        return false;
    }
    *entry = replacement;
    let _ = platform::protect(
        entry as usize,
        std::mem::size_of::<usize>(),
        platform::Protection::ReadOnly,
    );

    ORIGINAL.store(original, Ordering::SeqCst);
    ENTRY.store(entry as usize, Ordering::SeqCst);
    true
}

/// Restores the `OnRenderStart` vtable slot. `ORIGINAL` stays valid because a
/// hook that is already in flight still calls through it.
pub fn uninstall() {
    let entry = ENTRY.swap(0, Ordering::SeqCst);
    let original = ORIGINAL.load(Ordering::SeqCst);
    if entry == 0 || original == 0 {
        return;
    }
    if !unsafe {
        platform::protect(
            entry,
            std::mem::size_of::<usize>(),
            platform::Protection::ReadWrite,
        )
    } {
        return;
    }
    unsafe { std::ptr::write(entry as *mut usize, original) };
    let _ = unsafe {
        platform::protect(
            entry,
            std::mem::size_of::<usize>(),
            platform::Protection::ReadOnly,
        )
    };
    crate::core::logging::info(format!(
        "render hook: restored OnRenderStart entry {entry:#x}"
    ));
}

unsafe extern "system" fn on_render_start(this: *mut c_void) {
    let _hook = crate::runtime::HookCall::new();
    // Run the original first, like upstream: the game refreshes scene objects
    // and glow state inside this call, so applying chams afterwards keeps the
    // model attributes from being overwritten between frames.
    let original = ORIGINAL.load(Ordering::SeqCst);
    if original != 0 {
        let original: OnRenderStart = std::mem::transmute(original);
        original(this);
    }

    crate::runtime::on_game_frame();
    crate::game::light_hook::apply();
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
    fn patches_the_entry_in_place_and_chains_original() {
        // A dedicated page: `install` changes the page protection and restores
        // it, which is only safe on memory we own alone.
        let table = platform::alloc_executable(VTABLE_ENTRIES * std::mem::size_of::<usize>())
            .expect("page");
        let entries = table as *mut usize;

        unsafe {
            for index in 0..VTABLE_ENTRIES {
                entries.add(index).write(original as *const () as usize);
            }
            // A neighbouring slot must survive the patch untouched.
            entries.add(1).write(0x1234_5678);

            let mut object = FakeObject { vtable: entries };
            let mut instance = &mut object as *mut FakeObject as *mut c_void;
            let global = &mut instance as *mut *mut c_void as usize;

            assert!(install(global));
            // The object keeps its original table; only one entry changed.
            assert_eq!(object.vtable, entries);
            assert_ne!(
                *entries.add(ON_RENDER_START_INDEX),
                original as *const () as usize
            );

            let hook: unsafe extern "system" fn(*mut c_void) =
                std::mem::transmute(*entries.add(ON_RENDER_START_INDEX));
            hook(&mut object as *mut FakeObject as *mut c_void);

            assert_eq!(CALLS.load(Ordering::SeqCst), 1);
            assert_eq!(*entries.add(1), 0x1234_5678);

            // Installing again for the same table is a no-op, not a
            // self-referencing patch.
            assert!(install(global));
        }
    }
}
