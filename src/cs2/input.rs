//! Locates the live `CCSGOInput` object.
//!
//! The game's input system keeps the current view angles in
//! `CCSGOInput::m_angViewAngles` and copies them into `CUserCmd` during
//! `CreateMove`. Writing only `v_angle` is not enough on every tick: the input
//! system can overwrite it before the command is built. This module finds the
//! singleton without a code signature so the aimbot can write both copies.
//!
//! The lookup is RTTI-based: find the `10CCSGOInput` type name, follow the
//! pointer in its `type_info`, then read the vtable pointer stored in the
//! singleton. That survives game updates better than a hardcoded vtable RVA.

use crate::core::build::CLIENT_MODULE;
use crate::core::platform::{self, Module};

/// `CCSGOInput::m_angViewAngles` (a `QAngle`: pitch, yaw, roll).
pub const VIEW_ANGLES: i32 = 0x688;

/// Type name emitted by the compiler for `CCSGOInput` (`10` is the length).
const TYPE_NAME: &[u8] = b"10CCSGOInput\0";

/// Resolved address of the input singleton and the angle field offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputOffsets {
    pub instance: usize,
    pub view_angles: i32,
}

/// Finds `CCSGOInput` in the loaded client module.
pub fn resolve() -> Option<InputOffsets> {
    let module = platform::find_module(CLIENT_MODULE)?;
    let type_name = find_bytes(&module, TYPE_NAME)?;
    let executable = platform::executable_ranges();
    let writable = platform::writable_ranges();

    for typeinfo in find_typeinfos(&module, type_name) {
        let Some(vtable) = primary_vtable(&module, typeinfo, &executable) else {
            continue;
        };
        if let Some(instance) = find_instance(&module, vtable, &writable) {
            return Some(InputOffsets {
                instance,
                view_angles: VIEW_ANGLES,
            });
        }
    }
    None
}

/// Scans every readable module segment for `needle`. The type-name string is
/// small and exists once, so the first match is enough.
fn find_bytes(module: &Module, needle: &[u8]) -> Option<usize> {
    for segment in module.segments() {
        let bytes = unsafe { module.segment_bytes(segment) };
        if let Some(index) = find_subslice(bytes, needle) {
            return segment.start.checked_add(index);
        }
    }
    None
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// `type_info` stores the mangled name at `+0x08`, so an occurrence of
/// `type_name` is at `type_info + 0x08`. Code may also load the string address
/// as an immediate, so every candidate is validated by looking for a vtable
/// that points back to it.
fn find_typeinfos(module: &Module, type_name: usize) -> Vec<usize> {
    let mut found = Vec::new();
    for_each_pointer(module, |address, value| {
        if value == type_name {
            if let Some(candidate) = address.checked_sub(std::mem::size_of::<usize>()) {
                if !found.contains(&candidate) {
                    found.push(candidate);
                }
            }
        }
        None
    });
    found
}

/// Returns the most likely primary vtable. Multiple inheritance gives a class
/// several vtables that share one `type_info`; the compiler emits the primary
/// one first, so it is the lowest address whose entries are executable code.
/// The type name also appears as a code immediate, and `.rela.dyn` contains
/// relocation addends equal to real `type_info` pointers; the executable-entry
/// check discards both kinds of false positive.
fn primary_vtable(
    module: &Module,
    typeinfo: usize,
    executable: &[(usize, usize)],
) -> Option<usize> {
    let mut best: Option<usize> = None;
    for_each_pointer(module, |address, value| {
        if value != typeinfo {
            return None;
        }
        let vtable = address.checked_add(std::mem::size_of::<usize>())?;
        if vtable_entries(module, vtable, executable) == 0 {
            return None;
        }
        if best.map(|best| vtable < best).unwrap_or(true) {
            best = Some(vtable);
        }
        None
    });
    best
}

/// Counts leading qwords that point at executable code in the client image.
fn vtable_entries(module: &Module, vtable: usize, executable: &[(usize, usize)]) -> usize {
    let ranges = platform::readable_ranges();
    let mut count = 0;
    while count < 512 {
        let Some(address) = vtable.checked_add(count * std::mem::size_of::<usize>()) else {
            break;
        };
        if !platform::contains_readable(&ranges, address, std::mem::size_of::<usize>()) {
            break;
        }
        let Some(value) = (unsafe { platform::read::<usize>(address) }) else {
            break;
        };
        if !module.contains(value)
            || !platform::contains_readable(executable, value, std::mem::size_of::<u8>())
        {
            break;
        }
        count += 1;
    }
    count
}

/// Finds an object whose first qword is `vtable` and whose view angles look
/// sane. Only writable mappings are scanned: the singleton lives in `.bss`, and
/// a stray pointer-sized constant in `.text` must never be mistaken for it.
/// Reading a wrong candidate as an angle triple is harmless; writing to one
/// would not be, so the range check is deliberately strict.
fn find_instance(module: &Module, vtable: usize, writable: &[(usize, usize)]) -> Option<usize> {
    let ranges = platform::readable_ranges();
    for segment in module.segments() {
        if !platform::contains_readable(writable, segment.start, 1) {
            continue;
        }
        let bytes = unsafe { module.segment_bytes(segment) };
        let mut offset = 0;
        while offset + std::mem::size_of::<usize>() <= bytes.len() {
            let value = usize::from_ne_bytes(
                bytes[offset..offset + std::mem::size_of::<usize>()]
                    .try_into()
                    .ok()?,
            );
            let Some(address) = segment.start.checked_add(offset) else {
                break;
            };
            if value == vtable {
                let angles = address.checked_add(VIEW_ANGLES as usize)?;
                if platform::contains_readable(&ranges, angles, 3 * std::mem::size_of::<f32>()) {
                    let (pitch, yaw, roll) = unsafe {
                        (
                            platform::read::<f32>(angles)?,
                            platform::read::<f32>(angles + 4)?,
                            platform::read::<f32>(angles + 8)?,
                        )
                    };
                    if [pitch, yaw, roll].iter().all(|value| value.is_finite())
                        && pitch.abs() <= 90.0
                        && yaw.abs() <= 360.0
                        && roll.abs() <= 90.0
                    {
                        return Some(address);
                    }
                }
            }
            offset += std::mem::size_of::<usize>();
        }
    }
    None
}

/// Visits 8-byte-aligned values in the module's readable segments and stops
/// when `visit` returns `Some`.
fn for_each_pointer(
    module: &Module,
    mut visit: impl FnMut(usize, usize) -> Option<usize>,
) -> Option<usize> {
    for segment in module.segments() {
        let bytes = unsafe { module.segment_bytes(segment) };
        let mut offset = 0;
        while offset + std::mem::size_of::<usize>() <= bytes.len() {
            let value = usize::from_ne_bytes(
                bytes[offset..offset + std::mem::size_of::<usize>()]
                    .try_into()
                    .ok()?,
            );
            let address = segment.start.checked_add(offset)?;
            if let Some(found) = visit(address, value) {
                return Some(found);
            }
            offset += std::mem::size_of::<usize>();
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_subslice_at_start_and_end() {
        assert_eq!(find_subslice(b"abc", b"abc"), Some(0));
        assert_eq!(find_subslice(b"xxabc", b"abc"), Some(2));
        assert_eq!(find_subslice(b"abcxx", b"abc"), Some(0));
        assert_eq!(find_subslice(b"ab", b"abc"), None);
        assert_eq!(find_subslice(b"abc", b""), None);
    }
}
