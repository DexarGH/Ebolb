//! Hook primitives.
//!
//! Only virtual-method-table hooking is implemented, ported from
//! `Vmt/VmtCopy.h` / `Vmt/VmtSwapper.h`:
//!
//! * the original table is never modified;
//! * a copy of the table is installed into the object;
//! * replacing one entry keeps every other entry intact.
//!
//! Inline (trampoline) hooks are intentionally not implemented. The future
//! ImGui render hook can be a VMT hook on `CViewRender`.

use std::ffi::c_void;

/// A VMT hook that owns its replacement table.
///
/// # Safety
///
/// The vtable must belong to a live object and contain at least `len` entries.
/// `install` writes through the `slot` pointer (the object's vtable field);
/// the caller must keep the object alive until `uninstall`.
pub struct VmtHook {
    original: *mut usize,
    replacement: Box<[usize]>,
    slot: Option<*mut *mut usize>,
    installed: bool,
}

impl VmtHook {
    /// Copies `len` entries of `vtable` into a private replacement table.
    pub unsafe fn new(vtable: *mut usize, len: usize) -> Self {
        assert!(!vtable.is_null(), "vtable cannot be null");
        assert!(len > 0, "vtable length cannot be zero");

        let mut replacement = Vec::with_capacity(len);
        for index in 0..len {
            replacement.push(vtable.add(index).read());
        }

        Self {
            original: vtable,
            replacement: replacement.into_boxed_slice(),
            slot: None,
            installed: false,
        }
    }

    /// Replaces entry `index`, returning the original function pointer.
    pub unsafe fn hook(&mut self, index: usize, replacement: *mut c_void) -> Option<*mut c_void> {
        if index >= self.replacement.len() {
            return None;
        }
        let original = self.original.add(index).read();
        self.replacement[index] = replacement as usize;
        Some(original as *mut c_void)
    }

    /// Points the object's vtable at the replacement table.
    pub unsafe fn install(&mut self, slot: *mut *mut usize) -> bool {
        if self.installed || slot.is_null() {
            return false;
        }
        *slot = self.replacement.as_mut_ptr();
        self.slot = Some(slot);
        self.installed = true;
        true
    }

    /// Restores the original vtable (does not restore hooked entries on the
    /// original table — it was never modified).
    pub unsafe fn uninstall(&mut self) {
        if let Some(slot) = self.slot.take() {
            *slot = self.original;
        }
        self.installed = false;
    }

    pub fn is_installed(&self) -> bool {
        self.installed
    }

    pub fn original_vtable(&self) -> *mut usize {
        self.original
    }

    pub fn replacement_vtable(&self) -> *mut usize {
        self.replacement.as_ptr() as *mut usize
    }
}

impl Drop for VmtHook {
    fn drop(&mut self) {
        unsafe { self.uninstall() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first() -> usize {
        1
    }

    fn second() -> usize {
        2
    }

    fn hooked() -> usize {
        3
    }

    fn address(function: fn() -> usize) -> usize {
        function as *const () as usize
    }

    #[test]
    fn swaps_and_restores_entries() {
        let mut table = [address(first), address(second)];
        let mut slot: *mut usize = table.as_mut_ptr();

        unsafe {
            let mut hook = VmtHook::new(slot, table.len());
            let original = hook.hook(0, address(hooked) as *mut c_void);
            assert_eq!(original.unwrap() as usize, address(first));

            assert!(hook.install(&mut slot));
            assert_eq!(slot, hook.replacement_vtable());

            let callable: extern "C" fn() -> usize = std::mem::transmute(*slot);
            assert_eq!(callable(), 3);

            // Entry 1 is untouched.
            let untouched: extern "C" fn() -> usize = std::mem::transmute(*slot.add(1));
            assert_eq!(untouched(), 2);

            hook.uninstall();
            assert_eq!(slot, table.as_mut_ptr());
            assert!(!hook.is_installed());
        }
    }

    #[test]
    fn rejects_out_of_range_index() {
        let mut table = [address(first)];
        unsafe {
            let mut hook = VmtHook::new(table.as_mut_ptr(), 1);
            assert!(hook.hook(1, address(hooked) as *mut c_void).is_none());
        }
    }
}
