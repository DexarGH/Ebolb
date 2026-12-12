//! Forcing the game's practice grenade camera preview on.
//!
//! `sv_grenade_trajectory_prac_pipreview` renders the small picture-in-picture
//! window that shows where a grenade will land. It is a boolean convar; the
//! cheat writes the live value directly instead of going through the console,
//! so the window is always on.
//!
//! The live `ConVar` nodes can be on the heap or in a module's writable data
//! (server/client convars are usually registered into module `.data`/`.bss`).
//! Their layout is: name pointer at `+0x00`, help pointer at `+0x20`, type at
//! `+0x28`, flags at `+0x30`, value union at `+0x40`.
//!
//! Scanning on the game thread froze the process before. This resolver runs on
//! its own thread and reads through `/proc/self/mem` in bounded chunks, which
//! cannot fault the game even if the heap or a module changes underneath it.

use std::fs::OpenOptions;
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use crate::core::logging;
use crate::core::platform::{self, Process};

const CAMERA_CVAR: &str = "sv_grenade_trajectory_prac_pipreview";
const HEAP_STEP: usize = 4 << 20;
const MAX_STRINGS: usize = 32;
const SCAN_ATTEMPTS: u32 = 3;
const MODULES: [&str; 5] = [
    "libserver.so",
    "libclient.so",
    "libengine2.so",
    "libtier0.so",
    "libhost.so",
];
const TIER0_MODULE: &str = "libtier0.so";
const G_PCVAR_RVA: usize = 0x50d688;
const CCVAR_VTABLE_RVA: usize = 0x4ac818;
const CVAR_LIST: usize = 0x50;
const CVAR_HEAD: usize = 0x58;
const CVAR_NODE_SIZE: usize = 0x10;
const CVAR_NEXT: usize = 0x0a;
const MAX_CVARS: usize = 1 << 16;
const RETRY_DELAY: Duration = Duration::from_secs(2);

/// Heap `ConVar` field offsets.
const NAME: usize = 0x00;
const HELP: usize = 0x20;
const TYPE: usize = 0x28;
const FLAGS: usize = 0x30;
const VALUE: usize = 0x40;
const NODE_LEN: usize = 0x60;

static SITES: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static SCANNING: AtomicBool = AtomicBool::new(false);
static SCAN_DONE: AtomicBool = AtomicBool::new(false);

/// Enables the preview if the live convar has already been found.
///
/// The first call starts a background scan and returns false. Later calls write
/// the value again if the game reset it.
pub fn enable_grenade_camera() -> bool {
    let sites = SITES.lock().map(|sites| sites.clone()).unwrap_or_default();
    if !sites.is_empty() {
        let mut enabled = false;
        for site in sites {
            enabled |= set_enabled(site);
        }
        return enabled;
    }
    start_scan();
    false
}

/// Starts a fresh scan, e.g. after a map change registered the server convar.
pub fn retry_grenade_camera() -> bool {
    SCAN_DONE.store(false, Ordering::Release);
    enable_grenade_camera()
}

fn start_scan() {
    if SCAN_DONE.load(Ordering::Acquire) || SCANNING.swap(true, Ordering::AcqRel) {
        return;
    }
    logging::info("grenade camera: scanning heap and module data for the PiP convar");
    let mut thread: libc::pthread_t = 0;
    let result = unsafe {
        libc::pthread_create(
            &mut thread,
            std::ptr::null(),
            scan_thread,
            std::ptr::null_mut(),
        )
    };
    if result != 0 {
        SCANNING.store(false, Ordering::Release);
        SCAN_DONE.store(true, Ordering::Release);
        logging::warn(format!(
            "grenade camera: cannot start convar resolver thread ({result})"
        ));
    }
}

extern "C" fn scan_thread(_: *mut libc::c_void) -> *mut libc::c_void {
    // Count the thread so the unload path waits for the heap scan to finish
    // before `dlclose` unmaps this code.
    let _live = crate::runtime::LiveThread::new();
    let mut sites = Vec::new();
    for _ in 0..SCAN_ATTEMPTS {
        sites = resolve_heap();
        if !sites.is_empty() {
            break;
        }
        std::thread::sleep(RETRY_DELAY);
    }

    SCANNING.store(false, Ordering::Release);
    SCAN_DONE.store(true, Ordering::Release);

    if sites.is_empty() {
        logging::warn(
            "grenade camera: sv_grenade_trajectory_prac_pipreview not found in heap or cvar list",
        );
        return std::ptr::null_mut();
    }
    for site in &sites {
        set_enabled(*site);
    }
    if let Ok(mut stored) = SITES.lock() {
        *stored = sites;
    }
    logging::info("grenade camera: sv_grenade_trajectory_prac_pipreview enabled");
    std::ptr::null_mut()
}

fn resolve_heap() -> Vec<usize> {
    let Some(process) = Process::current() else {
        return Vec::new();
    };
    let mut read_ranges = platform::heap_ranges();
    let mut write_ranges = read_ranges.clone();
    for name in MODULES {
        let Some(module) = process.find_module(name) else {
            continue;
        };
        for segment in module.segments() {
            if segment.len() == 0 {
                continue;
            }
            read_ranges.push((segment.start, segment.end));
            if segment.writable {
                write_ranges.push((segment.start, segment.end));
            }
        }
    }
    read_ranges.sort_unstable();
    read_ranges.dedup();
    write_ranges.sort_unstable();
    write_ranges.dedup();
    if read_ranges.is_empty() || write_ranges.is_empty() {
        return Vec::new();
    }

    let mut sites = resolve_cvar_interface(&process);
    if !sites.is_empty() {
        return sites;
    }

    let needle = format!("{CAMERA_CVAR}\0").into_bytes();
    let mut strings = Vec::new();
    for (start, end) in &read_ranges {
        scan_heap(&process, *start, *end, &needle, |address| {
            strings.push(address)
        });
    }
    strings.sort_unstable();
    strings.dedup();
    strings.truncate(MAX_STRINGS);

    for string in strings {
        let pointer = (string as u64).to_le_bytes();
        for (start, end) in &write_ranges {
            scan_heap(&process, *start, *end, &pointer, |site| {
                if let Some(site) = validate(&process, site, string) {
                    if !sites.contains(&site) {
                        sites.push(site);
                    }
                }
            });
        }
    }
    sites
}

/// Walks the engine's registered-convar list. This is the authoritative path:
/// it also works when the `ConVar` object is in module data and the name
/// string lives in another module.
fn resolve_cvar_interface(process: &Process) -> Vec<usize> {
    let Some(tier0) = process.find_module(TIER0_MODULE) else {
        crate::core::logging::debug("grenade camera: libtier0.so is not loaded");
        return Vec::new();
    };
    let base = tier0.base();
    let vtable = (base + CCVAR_VTABLE_RVA) as u64;
    let mut sites = Vec::new();

    // First try the stable global, then scan tier0's writable data for the
    // CCvar instance in case the RVA moved with a game update.
    match read_u64(process, base + G_PCVAR_RVA) {
        Some(icvar) if icvar != 0 => {
            collect_interface_sites(process, icvar as usize, vtable, &mut sites);
            if sites.is_empty() {
                crate::core::logging::info(format!(
                    "grenade camera: g_pCVar object at {icvar:#x} had no matching convar"
                ));
            }
        }
        _ => crate::core::logging::debug("grenade camera: g_pCVar is not initialized yet"),
    }
    if sites.is_empty() {
        for segment in tier0.segments() {
            if !segment.writable || segment.len() == 0 {
                continue;
            }
            let needle = vtable.to_le_bytes();
            scan_heap(process, segment.start, segment.end, &needle, |address| {
                collect_interface_sites(process, address, vtable, &mut sites);
            });
        }
    }
    sites
}

fn collect_interface_sites(process: &Process, icvar: usize, vtable: u64, sites: &mut Vec<usize>) {
    if let Some(found) = cvar_sites(process, icvar, vtable) {
        for site in found {
            if !sites.contains(&site) {
                sites.push(site);
            }
        }
    }
}

fn cvar_sites(process: &Process, icvar: usize, expected_vtable: u64) -> Option<Vec<usize>> {
    if icvar == 0 {
        return None;
    }
    let vtable = read_u64(process, icvar)?;
    if vtable != expected_vtable {
        crate::core::logging::debug(format!(
            "grenade camera: CCvar candidate {icvar:#x} has vtable {vtable:#x}, expected {expected_vtable:#x}"
        ));
        return None;
    }
    let list = read_u64(process, icvar.checked_add(CVAR_LIST)?)? as usize;
    let mut index = read_u16(process, icvar.checked_add(CVAR_HEAD)?)? as usize;
    if list == 0 || index == usize::from(u16::MAX) || index >= MAX_CVARS {
        return None;
    }
    crate::core::logging::debug(format!(
        "grenade camera: walking convars from CCvar {icvar:#x} list {list:#x} head {index}"
    ));

    let mut sites = Vec::new();
    let mut walked = 0usize;
    while index != usize::from(u16::MAX) && walked < MAX_CVARS {
        walked += 1;
        let address = list.checked_add(index.checked_mul(CVAR_NODE_SIZE)?)?;
        let Some(var) = read_u64(process, address) else {
            break;
        };
        let var = var as usize;
        let Some(next) = read_u16(process, address.checked_add(CVAR_NEXT)?) else {
            break;
        };
        index = next as usize;
        if var == 0 {
            continue;
        }
        let Some(name) = read_u64(process, var) else {
            continue;
        };
        let name = name as usize;
        let Some(text) = read_string(process, name, 160) else {
            continue;
        };
        if text == CAMERA_CVAR {
            if let Some(site) = validate(process, var, name) {
                sites.push(site);
            } else {
                crate::core::logging::info(format!(
                    "grenade camera: found {CAMERA_CVAR} in cvar list but its layout did not validate"
                ));
            }
        }
    }
    crate::core::logging::info(format!(
        "grenade camera: walked {walked} convars, found {} matching sites",
        sites.len()
    ));
    Some(sites)
}

fn read_u16(process: &Process, address: usize) -> Option<u16> {
    let mut bytes = [0u8; 2];
    process
        .read(address, &mut bytes)
        .then(|| u16::from_le_bytes(bytes))
}

fn scan_heap(
    process: &Process,
    start: usize,
    end: usize,
    needle: &[u8],
    mut visit: impl FnMut(usize),
) {
    if needle.is_empty() || end <= start || end - start < needle.len() {
        return;
    }
    let len = end - start;
    let overlap = needle.len() - 1;
    let mut buffer = vec![0u8; (HEAP_STEP + overlap).min(len)];
    let mut offset = 0;
    while offset < len {
        let take = (HEAP_STEP + overlap).min(len - offset);
        let bytes = &mut buffer[..take];
        if !process.read(start + offset, bytes) {
            offset += HEAP_STEP;
            continue;
        }
        let mut from = 0;
        while let Some(index) = find_bytes(&bytes[from..], needle) {
            visit(start + offset + from + index);
            from += index + 1;
        }
        if take < HEAP_STEP + overlap {
            break;
        }
        offset += HEAP_STEP;
    }
}

fn validate(process: &Process, site: usize, string: usize) -> Option<usize> {
    if read_u64(process, site + NAME)? != string as u64 {
        return None;
    }

    let help = read_u64(process, site + HELP)? as usize;
    let help = read_string(process, help, 160)?;
    if help.is_empty() || !help.chars().all(|c| c.is_ascii_graphic() || c == ' ') {
        return None;
    }

    let kind = read_u32(process, site + TYPE)?;
    let flags = read_u32(process, site + FLAGS)?;
    if flags > 0x1000_0000 {
        return None;
    }

    let raw = read_u64(process, site + VALUE)?;
    if kind & 0xffff == 7 {
        let value = f32::from_bits(raw as u32);
        if !value.is_finite() || (value != 0.0 && value != 1.0) {
            return None;
        }
    } else {
        let value = raw as u32 as i32;
        if value != 0 && value != 1 {
            return None;
        }
    }
    Some(site)
}

fn set_enabled(site: usize) -> bool {
    let Some(process) = Process::current() else {
        return false;
    };
    let Some(kind) = read_u32(&process, site + TYPE) else {
        return false;
    };
    let bits = if kind & 0xffff == 7 {
        1.0f32.to_bits()
    } else {
        1i32 as u32
    };
    write_value(site + VALUE, bits)
}

fn read_u64(process: &Process, address: usize) -> Option<u64> {
    let mut bytes = [0u8; 8];
    process
        .read(address, &mut bytes)
        .then(|| u64::from_le_bytes(bytes))
}

fn read_u32(process: &Process, address: usize) -> Option<u32> {
    let mut bytes = [0u8; 4];
    process
        .read(address, &mut bytes)
        .then(|| u32::from_le_bytes(bytes))
}

fn read_string(process: &Process, address: usize, max: usize) -> Option<String> {
    if address == 0 {
        return None;
    }
    let mut bytes = Vec::with_capacity(32);
    for offset in 0..max {
        let current = address.checked_add(offset)?;
        let mut byte = [0u8; 1];
        if !process.read(current, &mut byte) {
            return None;
        }
        if byte[0] == 0 {
            break;
        }
        bytes.push(byte[0]);
    }
    (!bytes.is_empty()).then(|| String::from_utf8_lossy(&bytes).into_owned())
}

/// Writes through `/proc/self/mem` so a freed heap node returns an I/O error
/// instead of raising SIGSEGV in the game.
fn write_value(address: usize, bits: u32) -> bool {
    let Ok(file) = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/proc/self/mem")
    else {
        return false;
    };
    file.write_at(&bits.to_le_bytes(), address as u64).is_ok()
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    let first = needle[0];
    let last = haystack.len() - needle.len();
    let mut index = 0;
    while index <= last {
        let found = haystack[index..=last]
            .iter()
            .position(|byte| *byte == first)?;
        let at = index + found;
        if haystack[at..at + needle.len()] == *needle {
            return Some(at);
        }
        index = at + 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[repr(align(8))]
    struct Node([u8; NODE_LEN]);

    fn node(name: *const u8, help: *const u8, kind: u32, value: u64) -> Box<Node> {
        let mut node = Box::new(Node([0u8; NODE_LEN]));
        let base = node.0.as_mut_ptr() as usize;
        unsafe {
            platform::write(base + NAME, name as usize);
            platform::write(base + HELP, help as usize);
            platform::write(base + TYPE, kind);
            platform::write(base + FLAGS, 0u64);
            platform::write(base + VALUE, value);
        }
        node
    }

    #[test]
    fn validates_and_enables_a_float_heap_node() {
        let name = b"sv_grenade_trajectory_prac_pipreview\0";
        let help = b"Shows grenade trajectory practice picture-in-picture preview\0";
        let mut node = node(name.as_ptr(), help.as_ptr(), 7, 0.0f32.to_bits() as u64);
        let site = node.0.as_mut_ptr() as usize;
        let process = Process::current().unwrap();
        assert_eq!(validate(&process, site, name.as_ptr() as usize), Some(site));
        assert!(set_enabled(site));
        assert_eq!(unsafe { platform::read::<f32>(site + VALUE) }, Some(1.0));
    }

    #[test]
    fn validates_and_enables_an_int_heap_node() {
        let name = b"sv_grenade_trajectory_prac_pipreview\0";
        let help = b"Shows grenade trajectory practice picture-in-picture preview\0";
        let node = node(name.as_ptr(), help.as_ptr(), 3, 0);
        let site = node.0.as_ptr() as usize;
        let process = Process::current().unwrap();
        assert_eq!(validate(&process, site, name.as_ptr() as usize), Some(site));
        assert!(set_enabled(site));
        assert_eq!(unsafe { platform::read::<i32>(site + VALUE) }, Some(1));
    }

    #[test]
    fn walks_the_linked_cvar_list() {
        const FAKE_VTABLE: u64 = 0x1234_5678;
        let name = b"sv_grenade_trajectory_prac_pipreview\0";
        let help = b"Shows grenade trajectory practice picture-in-picture preview\0";
        let node = node(name.as_ptr(), help.as_ptr(), 0, 0);

        let mut icvar = Box::new([0u8; 0x60]);
        let mut list = Box::new([0u8; 0x20]);
        let icvar_base = icvar.as_mut_ptr() as usize;
        let list_base = list.as_mut_ptr() as usize;
        unsafe {
            platform::write(icvar_base, FAKE_VTABLE);
            platform::write(icvar_base + CVAR_LIST, list_base as u64);
            platform::write(icvar_base + CVAR_HEAD, 0u16);
            platform::write(list_base, node.0.as_ptr() as u64);
            platform::write(list_base + CVAR_NEXT, u16::MAX);
        }

        let process = Process::current().unwrap();
        assert_eq!(
            cvar_sites(&process, icvar_base, FAKE_VTABLE),
            Some(vec![node.0.as_ptr() as usize])
        );
    }

    #[test]
    fn rejects_a_non_boolean_value() {
        let name = b"sv_grenade_trajectory_prac_pipreview\0";
        let help = b"Shows grenade trajectory practice picture-in-picture preview\0";
        let node = node(name.as_ptr(), help.as_ptr(), 7, 2.5f32.to_bits() as u64);
        let site = node.0.as_ptr() as usize;
        let process = Process::current().unwrap();
        assert_eq!(validate(&process, site, name.as_ptr() as usize), None);
    }
}
