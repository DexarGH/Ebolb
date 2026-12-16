//! Particle effect recolouring.
//!
//! CS2 submits every live `CParticleCollection` through one routine in
//! `libparticles.so`. The render context it receives carries an RGBA multiplier
//! at `+0x20`; the renderer multiplies it with the material's definition colour
//! before building the draw command, so writing that field tints the whole
//! effect without creating materials.
//!
//! The submit routine has exactly one call site, inside the recursive render
//! walk. Patching that `call rel32` (instead of the function prologue) keeps the
//! original body intact, so the hook can call it directly and needs no
//! relocated instruction. The call site is far outside the ±2 GiB a `rel32`
//! can reach from this library, so the call is first pointed at a tiny
//! `movabs rax, hook; jmp rax` stub allocated next to `libparticles.so`.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::Mutex;

use crate::core::{logging, pattern, platform};
use crate::cs2::patterns;

const MODULE: &str = "libparticles.so";
const COLOR_OFFSET: usize = 0x20;
const MAX_NAME: usize = 160;
const STUB_LEN: usize = 16;
const STUB_ALLOC_LEN: usize = 32;

const IMPACTS: u32 = 1;
const EXPLOSION: u32 = 2;
const FIRE: u32 = 4;

static INSTALLED: AtomicBool = AtomicBool::new(false);
static INSTALL_LOCK: Mutex<()> = Mutex::new(());
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static CALL_SITE: AtomicUsize = AtomicUsize::new(0);
static CATEGORIES: AtomicU32 = AtomicU32::new(0);
static IMPACTS_COLOR: AtomicU32 = AtomicU32::new(0);
static EXPLOSION_COLOR: AtomicU32 = AtomicU32::new(0);
static FIRE_COLOR: AtomicU32 = AtomicU32::new(0);
static LOGGED: AtomicU32 = AtomicU32::new(0);

/// Updates the tint atomics read by the hook. Called every tick; `None`
/// disables that category. Colours are `0..=1` RGB.
pub fn configure(impacts: Option<[f32; 3]>, explosion: Option<[f32; 3]>, fire: Option<[f32; 3]>) {
    let mut mask = 0;
    if let Some(color) = impacts {
        IMPACTS_COLOR.store(pack(color), Ordering::Release);
        mask |= IMPACTS;
    }
    if let Some(color) = explosion {
        EXPLOSION_COLOR.store(pack(color), Ordering::Release);
        mask |= EXPLOSION;
    }
    if let Some(color) = fire {
        FIRE_COLOR.store(pack(color), Ordering::Release);
        mask |= FIRE;
    }
    CATEGORIES.store(mask, Ordering::Release);
}

pub fn installed() -> bool {
    INSTALLED.load(Ordering::Acquire)
}

/// Resolves the signature and patches the submit call site. Safe to call on
/// every startup; a second call is a no-op.
pub fn install() -> bool {
    if INSTALLED.load(Ordering::Acquire) {
        return true;
    }
    let _guard = INSTALL_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if INSTALLED.load(Ordering::Acquire) {
        return true;
    }

    let Some(module) = platform::find_module(MODULE) else {
        logging::warn("particles: libparticles.so is not loaded");
        return false;
    };
    let call_site = match pattern::resolve(&module, &patterns::PARTICLE_RENDER_CALL) {
        Ok(pattern::Resolved::Address(address)) if address != 0 => address,
        _ => {
            logging::warn("particles: submit call signature not found");
            return false;
        }
    };
    if !module.contains(call_site) {
        logging::warn(format!(
            "particles: submit call outside {MODULE} ({call_site:#x})"
        ));
        return false;
    }
    let Some(target) = call_target(call_site) else {
        logging::warn("particles: submit call target is unreadable");
        return false;
    };
    if !module.contains(target) || !prologue_matches(target) {
        logging::warn(format!(
            "particles: submit call target {target:#x} is not the expected routine"
        ));
        return false;
    }
    let Some(trampoline) = platform::alloc_executable_near(call_site, STUB_ALLOC_LEN) else {
        logging::warn("particles: no executable memory near libparticles.so");
        return false;
    };
    if !write_stub(trampoline) {
        logging::warn(format!(
            "particles: cannot write trampoline at {trampoline:#x}"
        ));
        return false;
    }

    // Publish the original before the patch becomes visible: the hook may run
    // on a particle worker thread as soon as the call is redirected.
    ORIGINAL.store(target, Ordering::Release);
    CALL_SITE.store(call_site, Ordering::Release);
    if !patch_relative_call(call_site, trampoline) {
        logging::warn(format!(
            "particles: cannot redirect call at {call_site:#x} to {trampoline:#x}"
        ));
        return false;
    }

    INSTALLED.store(true, Ordering::Release);
    logging::info(format!(
        "particles: submit call {call_site:#x} -> {trampoline:#x}, original {target:#x}"
    ));
    true
}

/// Restores the original call target. The hook always chains the original, so
/// no in-flight call can jump through a cleared pointer.
pub fn uninstall() {
    let _guard = INSTALL_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if !INSTALLED.swap(false, Ordering::AcqRel) {
        return;
    }
    CATEGORIES.store(0, Ordering::Release);
    let call_site = CALL_SITE.load(Ordering::Acquire);
    let target = ORIGINAL.load(Ordering::Acquire);
    if call_site != 0 && target != 0 {
        let _ = patch_relative_call(call_site, target);
    }
    logging::info("particles: hook removed");
}

extern "C" fn submit_hook(coll: usize, context: usize, third: usize, fourth: usize) -> usize {
    let mask = CATEGORIES.load(Ordering::Acquire);
    if mask != 0 && context != 0 {
        tint(coll, context, mask);
    }
    call_original(coll, context, third, fourth)
}

fn tint(coll: usize, context: usize, mask: u32) {
    let ranges = platform::readable_ranges();
    let Some(name) = effect_name(&ranges, coll) else {
        return;
    };
    let Some(category) = classify(&name) else {
        return;
    };
    if mask & category == 0 {
        return;
    }
    if !platform::contains_readable(&ranges, context + COLOR_OFFSET, 4 * 4) {
        return;
    }
    let packed = match category {
        IMPACTS => IMPACTS_COLOR.load(Ordering::Relaxed),
        EXPLOSION => EXPLOSION_COLOR.load(Ordering::Relaxed),
        _ => FIRE_COLOR.load(Ordering::Relaxed),
    };
    let color = [
        channel(packed, 16),
        channel(packed, 8),
        channel(packed, 0),
        1.0,
    ];
    unsafe {
        let _ = platform::write::<[f32; 4]>(context + COLOR_OFFSET, color);
    }
    if LOGGED.fetch_or(category, Ordering::AcqRel) & category == 0 {
        logging::info(format!(
            "particles: tinting {} ({name})",
            category_name(category)
        ));
    }
}

fn call_original(coll: usize, context: usize, third: usize, fourth: usize) -> usize {
    let original = ORIGINAL.load(Ordering::Acquire);
    if original == 0 {
        return 0;
    }
    let function: extern "C" fn(usize, usize, usize, usize) -> usize =
        unsafe { std::mem::transmute(original) };
    function(coll, context, third, fourth)
}

/// `CParticleCollection -> owner -> definition -> name`.
///
/// The chain is confirmed on every live collection: `+0x18` holds the owner
/// wrapper, `+0x08` the shared definition handle and its first word the
/// definition pointer, whose first field is the `.vpcf` path.
fn effect_name(ranges: &[(usize, usize)], coll: usize) -> Option<String> {
    if !platform::contains_readable(ranges, coll, 8) {
        return None;
    }
    let owner = unsafe { platform::read_ptr(coll + 0x18) }?;
    if !platform::contains_readable(ranges, owner, 0x10) {
        return None;
    }
    let definition_handle = unsafe { platform::read_ptr(owner + 0x8) }?;
    if !platform::contains_readable(ranges, definition_handle, 8) {
        return None;
    }
    let definition = unsafe { platform::read_ptr(definition_handle) }?;
    let name = read_cstring(ranges, definition, MAX_NAME)?;
    contains_ignore_ascii_case(&name, ".vpcf").then_some(name)
}

fn read_cstring(ranges: &[(usize, usize)], address: usize, max: usize) -> Option<String> {
    let mut bytes = Vec::with_capacity(32);
    for offset in 0..max {
        let current = address.checked_add(offset)?;
        if !platform::contains_readable(ranges, current, 1) {
            return None;
        }
        let byte = unsafe { platform::read::<u8>(current) }?;
        if byte == 0 {
            return (!bytes.is_empty()).then(|| String::from_utf8_lossy(&bytes).into_owned());
        }
        bytes.push(byte);
    }
    None
}

fn classify(name: &str) -> Option<u32> {
    if contains_ignore_ascii_case(name, "explosion") || contains_ignore_ascii_case(name, "explode")
    {
        Some(EXPLOSION)
    } else if contains_ignore_ascii_case(name, "impact") {
        Some(IMPACTS)
    } else if ["fire", "burning", "molotov", "incendiary", "inferno"]
        .iter()
        .any(|needle| contains_ignore_ascii_case(name, needle))
    {
        Some(FIRE)
    } else {
        None
    }
}

fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    let needle = needle.as_bytes();
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

fn category_name(category: u32) -> &'static str {
    match category {
        IMPACTS => "impacts",
        EXPLOSION => "explosion",
        _ => "fire",
    }
}

fn pack(color: [f32; 3]) -> u32 {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    (channel(color[0]) << 16) | (channel(color[1]) << 8) | channel(color[2])
}

fn channel(packed: u32, shift: u32) -> f32 {
    ((packed >> shift) & 0xff) as f32 / 255.0
}

fn call_target(call_site: usize) -> Option<usize> {
    let displacement = unsafe { platform::read::<i32>(call_site + 1) }?;
    Some((call_site as i64 + 5 + displacement as i64) as usize)
}

fn prologue_matches(address: usize) -> bool {
    const PROLOGUE: [u8; 14] = [
        0x55, 0x48, 0x89, 0xE5, 0x41, 0x57, 0x49, 0x89, 0xFF, 0x41, 0x56, 0x49, 0x89, 0xF6,
    ];
    let mut bytes = [0u8; PROLOGUE.len()];
    for (offset, byte) in bytes.iter_mut().enumerate() {
        let Some(value) = (unsafe { platform::read::<u8>(address + offset) }) else {
            return false;
        };
        *byte = value;
    }
    bytes == PROLOGUE
}

fn write_stub(trampoline: usize) -> bool {
    let hook = submit_hook as *const () as u64;
    let mut stub = [0u8; STUB_LEN];
    stub[0] = 0x48;
    stub[1] = 0xB8;
    stub[2..10].copy_from_slice(&hook.to_le_bytes());
    stub[10] = 0xFF;
    stub[11] = 0xE0;
    unsafe {
        std::ptr::copy_nonoverlapping(stub.as_ptr(), trampoline as *mut u8, stub.len());
    }
    unsafe { platform::protect(trampoline, STUB_LEN, platform::Protection::ReadExecute) }
}

fn patch_relative_call(call_site: usize, destination: usize) -> bool {
    let relative = destination as i64 - (call_site as i64 + 5);
    if relative < i32::MIN as i64 || relative > i32::MAX as i64 {
        return false;
    }
    unsafe {
        if !platform::protect(call_site, 5, platform::Protection::ReadWriteExecute) {
            return false;
        }
        let written = platform::write::<i32>(call_site + 1, relative as i32);
        let _ = platform::protect(call_site, 5, platform::Protection::ReadExecute);
        written
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_effect_paths() {
        assert_eq!(
            classify("particles/explosion/explosion_he.vpcf"),
            Some(EXPLOSION)
        );
        assert_eq!(
            classify("particles/impact_fx/impact_flesh.vpcf"),
            Some(IMPACTS)
        );
        assert_eq!(
            classify("particles/burning_fx/barrel_burning_engine_fire.vpcf"),
            Some(FIRE)
        );
        assert_eq!(
            classify("particles/maps/de_overpass/path_particle_cable_dynamic.vpcf"),
            None
        );
    }

    #[test]
    fn explosion_wins_over_fire() {
        assert_eq!(
            classify("particles/explosion/explosion_fire.vpcf"),
            Some(EXPLOSION)
        );
    }

    #[test]
    fn packs_and_unpacks_colour() {
        let packed = pack([0.2, 1.0, 0.5]);
        assert_eq!(packed, (51 << 16) | (255 << 8) | 128);
        assert!((channel(packed, 16) - 51.0 / 255.0).abs() < f32::EPSILON);
        assert!((channel(packed, 8) - 1.0).abs() < f32::EPSILON);
        assert!((channel(packed, 0) - 128.0 / 255.0).abs() < f32::EPSILON);
    }

    #[test]
    fn clamps_out_of_range_colour() {
        assert_eq!(pack([-1.0, 2.0, 0.5]), (255 << 8) | 128);
    }

    #[test]
    fn resolves_relative_call_target() {
        let mut code = [0u8; 5];
        code[0] = 0xE8;
        code[1..5].copy_from_slice(&0x100i32.to_le_bytes());
        let call_site = code.as_ptr() as usize;
        assert_eq!(call_target(call_site), Some(call_site + 5 + 0x100));
    }

    #[test]
    fn patches_and_calls_a_synthetic_relative_call() {
        let page = platform::alloc_executable(0x1000).expect("executable page");
        let callee = [0xB8, 0x2A, 0x00, 0x00, 0x00, 0xC3]; // mov eax, 42; ret
        let caller = [0xE8, 0x00, 0x00, 0x00, 0x00, 0xC3]; // call next; ret
        unsafe {
            std::ptr::copy_nonoverlapping(callee.as_ptr(), page as *mut u8, callee.len());
            let call_site = page + 0x40;
            std::ptr::copy_nonoverlapping(caller.as_ptr(), call_site as *mut u8, caller.len());
            assert!(platform::protect(
                page,
                0x100,
                platform::Protection::ReadExecute
            ));
            assert!(patch_relative_call(call_site, page));
            assert_eq!(call_target(call_site), Some(page));
            let function: extern "C" fn() -> u32 = std::mem::transmute(call_site);
            assert_eq!(function(), 42);
        }
    }

    #[test]
    fn prologue_check_requires_the_expected_bytes() {
        let mut prologue: [u8; 14] = [
            0x55, 0x48, 0x89, 0xE5, 0x41, 0x57, 0x49, 0x89, 0xFF, 0x41, 0x56, 0x49, 0x89, 0xF6,
        ];
        assert!(prologue_matches(prologue.as_ptr() as usize));
        prologue[13] = 0;
        assert!(!prologue_matches(prologue.as_ptr() as usize));
    }
}
