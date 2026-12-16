//! Resolving live convars: the practice grenade camera preview and the
//! free-for-all flag.
//!
//! `sv_grenade_trajectory_prac_pipreview` renders the small picture-in-picture
//! window that shows where a grenade will land. It is a boolean convar; the
//! cheat writes the live value directly instead of going through the console,
//! so the window is always on.
//!
//! `mp_teammates_are_enemies` is the server convar deathmatch and other
//! free-for-all modes set to `1`. ESP, aimbot and triggerbot read it so they
//! treat every other player as a valid target even when the game still assigns
//! T/CT teams.
//!
//! The convar list can be empty before a match is fully registered, and
//! `libmatchmaking.so` already tracks the active `game_type`/`game_mode` for
//! Deathmatch (`1`/`2`). Reading those two values directly gives FFA detection
//! without depending on the client convar list.
//!
//! The live `ConVar` nodes can be on the heap or in a module's writable data
//! (server/client convars are usually registered into module `.data`/`.bss`).
//! Their layout is: name pointer at `+0x00`, help pointer at `+0x20`, type at
//! `+0x28`, flags at `+0x30`, value union at `+0x58`.
//!
//! Scanning on the game thread froze the process before. This resolver runs on
//! its own thread and reads through `/proc/self/mem` in bounded chunks, which
//! cannot fault the game even if the heap or a module changes underneath it.

use std::fs::OpenOptions;
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::core::logging;
use crate::core::platform::{self, Process};

const CAMERA_CVAR: &str = "sv_grenade_trajectory_prac_pipreview";
const FFA_CVAR: &str = "mp_teammates_are_enemies";
/// Global bloom override read by the renderer. `-1` keeps the map's own
/// post-processing strength; a positive value forces bloom and sets its scale.
const BLOOM_CVAR: &str = "r_csgo_render_post_bloom_strength";
const BLOOM_DEFAULT: f32 = -1.0;
const HEAP_STEP: usize = 4 << 20;
const MAX_STRINGS: usize = 32;
const SCAN_ATTEMPTS: u32 = 3;
const MODULES: [&str; 6] = [
    "libserver.so",
    "libclient.so",
    "libengine2.so",
    "libtier0.so",
    "libhost.so",
    "libmatchmaking.so",
];
const TIER0_MODULE: &str = "libtier0.so";
const MATCHMAKING_MODULE: &str = "libmatchmaking.so";
const CLIENT_MODULE: &str = "libclient.so";
const GAME_TYPE_CVAR: &str = "game_type";
const GAME_MODE_CVAR: &str = "game_mode";
const DEATHMATCH_TYPE: i32 = 1;
const DEATHMATCH_MODE: i32 = 2;
/// `ConVar` objects cache their `ConVarData*` at `+0x08`.
const MATCHMAKING_GAME_TYPE_REF: usize = 0x39a200;
const MATCHMAKING_GAME_MODE_REF: usize = 0x39a1f0;
/// `ConVar mp_teammates_are_enemies` in `libclient.so` `.bss`.
///
/// The client registers this convar itself (help: "When set, your teammates
/// act as enemies and all players are valid targets."). Reading the static
/// object avoids depending on the heap convar list, which is often empty
/// before a match is fully registered.
const CLIENT_FFA_REF: usize = 0x47715d0;
const CONVAR_REF_DATA: usize = 0x08;
const G_PCVAR_RVA: usize = 0x50d688;
const CVAR_LIST: usize = 0x50;
const CVAR_HEAD: usize = 0x58;
const CVAR_NODE_SIZE: usize = 0x10;
const CVAR_NEXT: usize = 0x0a;
const MAX_CVARS: usize = 1 << 16;
const RETRY_DELAY: Duration = Duration::from_secs(2);
const FFA_RETRY_INTERVAL: Duration = Duration::from_secs(30);

/// Live `ConVar` field offsets.
const NAME: usize = 0x00;
const HELP: usize = 0x20;
const TYPE: usize = 0x28;
const FLAGS: usize = 0x30;
const VALUE: usize = 0x58;
const NODE_LEN: usize = 0x60;

#[derive(Default)]
struct Resolved {
    camera: Vec<usize>,
    ffa: Vec<usize>,
    bloom: Vec<usize>,
}

#[derive(Clone, Copy)]
struct GameModeSites {
    game_type: usize,
    game_mode: usize,
}

static CAMERA_SITES: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static FFA_SITES: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static BLOOM_SITES: Mutex<Vec<usize>> = Mutex::new(Vec::new());
/// Bits of the bloom strength last written to the live cvar, so the render
/// thread does not hit `/proc/self/mem` every frame.
static BLOOM_APPLIED: Mutex<Option<u32>> = Mutex::new(None);
static SCANNING: AtomicBool = AtomicBool::new(false);
static SCAN_DONE: AtomicBool = AtomicBool::new(false);
static LAST_FFA: AtomicU8 = AtomicU8::new(u8::MAX);
static FFA_RETRY_AT: Mutex<Option<Instant>> = Mutex::new(None);
static CVAR_REPORTED: AtomicU8 = AtomicU8::new(0);
static GAME_MODE_SITES: Mutex<Option<GameModeSites>> = Mutex::new(None);
static GAME_MODE_SCANNING: AtomicBool = AtomicBool::new(false);
static GAME_MODE_RETRY_AT: Mutex<Option<Instant>> = Mutex::new(None);

/// Enables the preview if the live convar has already been found.
///
/// The first call starts a background scan and returns false. Later calls write
/// the value again if the game reset it.
pub fn enable_grenade_camera() -> bool {
    let sites = CAMERA_SITES
        .lock()
        .map(|sites| sites.clone())
        .unwrap_or_default();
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

/// Applies the night-mode bloom strength through the live renderer convar.
///
/// `None` restores the map default (`-1`). Returns false until the convar has
/// been resolved; the first call starts the background scan.
pub fn set_bloom_strength(strength: Option<f32>) -> bool {
    let desired = strength
        .map(|strength| strength.clamp(0.0, 4.0))
        .unwrap_or(BLOOM_DEFAULT);
    let bits = desired.to_bits();

    let sites = BLOOM_SITES
        .lock()
        .map(|sites| sites.clone())
        .unwrap_or_default();
    if sites.is_empty() {
        start_scan();
        return false;
    }
    if BLOOM_APPLIED.lock().ok().and_then(|applied| *applied) == Some(bits) {
        return true;
    }

    let mut applied = false;
    let mut written = bits;
    for site in sites {
        let Some(process) = Process::current() else {
            return false;
        };
        let Some(kind) = read_u32(&process, site + TYPE) else {
            continue;
        };
        let bits = if kind & 0xffff == 7 {
            desired.to_bits()
        } else {
            desired.round() as i32 as u32
        };
        if write_value(site + VALUE, bits) {
            applied = true;
            written = bits;
        }
    }
    if applied {
        if let Ok(mut stored) = BLOOM_APPLIED.lock() {
            *stored = Some(written);
        }
    }
    applied
}

/// Whether the server runs a free-for-all mode, i.e. teammates are enemies.
///
/// Deathmatch is detected from `libmatchmaking.so` (`game_type` `1`,
/// `game_mode` `2`), which works even before the client convar list is
/// populated. `mp_teammates_are_enemies` is still honoured because custom
/// servers can enable FFA in any mode.
///
/// Returns `None` until one of the two sources has resolved; callers treat
/// that as "not FFA" and keep the normal team filter.
pub fn is_ffa() -> Option<bool> {
    let convar = convar_ffa();
    let game_mode = game_mode();
    let mode_ffa = game_mode.map(|(game_type, game_mode)| deathmatch(game_type, game_mode));
    let Some(ffa) = combine_ffa(mode_ffa, convar) else {
        return None;
    };

    let state = u8::from(ffa);
    let previous = LAST_FFA.swap(state, Ordering::Relaxed);
    if previous != u8::MAX && previous != state {
        if let Some((game_type, game_mode)) = game_mode {
            logging::info(format!(
                "FFA: {state} (game_type = {game_type}, game_mode = {game_mode})"
            ));
        } else {
            logging::info(format!("FFA: mp_teammates_are_enemies = {state}"));
        }
    }
    Some(ffa)
}

/// Deathmatch assigns T/CT teams for spawns but every player is a valid target.
fn deathmatch(game_type: i32, game_mode: i32) -> bool {
    game_type == DEATHMATCH_TYPE && game_mode == DEATHMATCH_MODE
}

/// FFA is true if either source says so; `None` only when both are unknown.
fn combine_ffa(mode: Option<bool>, convar: Option<bool>) -> Option<bool> {
    match (mode, convar) {
        (Some(mode), Some(convar)) => Some(mode || convar),
        (Some(mode), None) => Some(mode),
        (None, Some(convar)) => Some(convar),
        (None, None) => None,
    }
}

/// Reads the live `mp_teammates_are_enemies` value.
///
/// The static client convar is authoritative, so it is checked first. The heap
/// scan is only a fallback for a game update that moves the static object.
fn convar_ffa() -> Option<bool> {
    let direct = direct_convar_ffa();
    if direct == Some(true) {
        return direct;
    }
    scan_convar_ffa().or(direct)
}

/// Reads `mp_teammates_are_enemies` through the static `ConVar` in
/// `libclient.so`, validating the name before trusting the value.
fn direct_convar_ffa() -> Option<bool> {
    let module = platform::find_module(CLIENT_MODULE)?;
    let reference = module.base().checked_add(CLIENT_FFA_REF)?;
    let ranges = platform::readable_ranges();
    if !platform::contains_readable(&ranges, reference + CONVAR_REF_DATA, 8) {
        return None;
    }
    let data = unsafe { platform::read_ptr(reference + CONVAR_REF_DATA) }?;
    if !platform::contains_readable(&ranges, data, VALUE + 1) {
        return None;
    }
    let name = platform::read_cstring(unsafe { platform::read_ptr(data)? }, 64)?;
    if name != FFA_CVAR {
        return None;
    }
    let value = unsafe { platform::read::<u8>(data + VALUE) }?;
    report_once(0x04, || {
        "convar scanner: using the static mp_teammates_are_enemies".to_owned()
    });
    Some(value != 0)
}

/// Reads the live `mp_teammates_are_enemies` value, if the heap scan found it.
fn scan_convar_ffa() -> Option<bool> {
    let sites = FFA_SITES
        .lock()
        .map(|sites| sites.clone())
        .unwrap_or_default();
    if sites.is_empty() {
        if !SCAN_DONE.load(Ordering::Acquire) {
            start_scan();
            return None;
        }
        // The server convar can be registered after our first scan (e.g. a
        // map load that happens while the cheat is already injected). Retry
        // the cheap interface lookup in the background instead of walking the
        // convar list on the game thread.
        request_ffa_retry();
        return None;
    }

    let ranges = platform::readable_ranges();
    let mut ffa = false;
    let mut read_any = false;
    for site in sites {
        let Some(address) = site.checked_add(VALUE) else {
            continue;
        };
        if !platform::contains_readable(&ranges, address, std::mem::size_of::<i32>()) {
            continue;
        }
        read_any = true;
        let value = unsafe { platform::read::<i32>(address) }.unwrap_or(0);
        ffa |= value != 0;
    }
    if !read_any {
        // The server unloaded/remapped its convars (e.g. a map change); drop
        // the stale pointers and let the retry find the new nodes.
        if let Ok(mut stored) = FFA_SITES.lock() {
            stored.clear();
        }
        request_ffa_retry();
        return None;
    }
    Some(ffa)
}

/// Reads the active `game_type`/`game_mode` from `libmatchmaking.so`.
///
/// Returns `None` until the sites have been resolved in the background.
fn game_mode() -> Option<(i32, i32)> {
    let sites = *GAME_MODE_SITES.lock().ok()?;
    if let Some(sites) = sites {
        if let Some(mode) = read_game_mode(sites) {
            return Some(mode);
        }
        if let Ok(mut stored) = GAME_MODE_SITES.lock() {
            *stored = None;
        }
    }
    start_game_mode_scan();
    None
}

fn read_game_mode(sites: GameModeSites) -> Option<(i32, i32)> {
    let ranges = platform::readable_ranges();
    let read = |site: usize| {
        let address = site.checked_add(VALUE)?;
        if !platform::contains_readable(&ranges, address, std::mem::size_of::<i32>()) {
            return None;
        }
        unsafe { platform::read::<i32>(address) }
    };
    let game_type = read(sites.game_type)?;
    let game_mode = read(sites.game_mode)?;
    (game_type >= 0 && game_type < 0x100 && game_mode >= 0 && game_mode < 0x100)
        .then_some((game_type, game_mode))
}

fn start_game_mode_scan() {
    let now = Instant::now();
    {
        let Ok(mut next) = GAME_MODE_RETRY_AT.lock() else {
            return;
        };
        if next.is_some_and(|at| now < at) {
            return;
        }
        *next = Some(now + FFA_RETRY_INTERVAL);
    }
    if GAME_MODE_SCANNING.swap(true, Ordering::AcqRel) {
        return;
    }
    let mut thread: libc::pthread_t = 0;
    let result = unsafe {
        libc::pthread_create(
            &mut thread,
            std::ptr::null(),
            game_mode_thread,
            std::ptr::null_mut(),
        )
    };
    if result != 0 {
        GAME_MODE_SCANNING.store(false, Ordering::Release);
        logging::warn(format!(
            "game mode: cannot start resolver thread ({result})"
        ));
    }
}

extern "C" fn game_mode_thread(_: *mut libc::c_void) -> *mut libc::c_void {
    let _live = crate::runtime::LiveThread::new();
    let mut found = None;
    for attempt in 0..SCAN_ATTEMPTS {
        if let Some(process) = Process::current() {
            found = resolve_game_mode(&process);
            if found.is_some() {
                break;
            }
        }
        if attempt + 1 < SCAN_ATTEMPTS {
            std::thread::sleep(RETRY_DELAY);
        }
    }
    match found {
        Some(sites) => {
            if let Ok(mut stored) = GAME_MODE_SITES.lock() {
                *stored = Some(sites);
            }
            if let Some((game_type, game_mode)) = read_game_mode(sites) {
                logging::info(format!(
                    "game mode: game_type = {game_type}, game_mode = {game_mode}"
                ));
            } else {
                logging::info("game mode: resolved game_type/game_mode");
            }
        }
        None => logging::warn("game mode: game_type/game_mode not found in libmatchmaking.so"),
    }
    GAME_MODE_SCANNING.store(false, Ordering::Release);
    std::ptr::null_mut()
}

fn resolve_game_mode(process: &Process) -> Option<GameModeSites> {
    if let Some(module) = process.find_module(MATCHMAKING_MODULE) {
        let base = module.base();
        let game_type = read_convar_ref(process, base + MATCHMAKING_GAME_TYPE_REF, GAME_TYPE_CVAR);
        let game_mode = read_convar_ref(process, base + MATCHMAKING_GAME_MODE_REF, GAME_MODE_CVAR);
        if let (Some(game_type), Some(game_mode)) = (game_type, game_mode) {
            return Some(GameModeSites {
                game_type,
                game_mode,
            });
        }
    }
    resolve_game_mode_by_scan(process)
}

/// Decodes a `ConVar` object whose `ConVarData*` lives at `+0x08`.
///
/// References are accepted: `game_type`/`game_mode` can be registered as
/// client-side references that the server updates.
fn read_convar_ref(process: &Process, reference: usize, expected: &str) -> Option<usize> {
    let data = read_u64(process, reference + CONVAR_REF_DATA)? as usize;
    let name = read_string(process, read_u64(process, data)? as usize, 64)?;
    if name != expected || !(1..=6).contains(&read_u16(process, data + TYPE)?) {
        return None;
    }
    Some(data)
}

/// Fallback for a game update that moves the `ConVar` refs: scan the known
/// writable ranges for a `ConVarData` whose name points at the target string.
fn resolve_game_mode_by_scan(process: &Process) -> Option<GameModeSites> {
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
        return None;
    }

    Some(GameModeSites {
        game_type: find_int_convar(process, &read_ranges, &write_ranges, GAME_TYPE_CVAR)?,
        game_mode: find_int_convar(process, &read_ranges, &write_ranges, GAME_MODE_CVAR)?,
    })
}

/// Finds the integer `ConVarData` for `name` by locating the name string and
/// then the writable pointer to it. `game_type`/`game_mode` are not booleans,
/// so the value is only range-checked.
fn find_int_convar(
    process: &Process,
    read_ranges: &[(usize, usize)],
    write_ranges: &[(usize, usize)],
    name: &str,
) -> Option<usize> {
    let needle = format!("{name}\0").into_bytes();
    let mut strings = Vec::new();
    for (start, end) in read_ranges {
        scan_heap(process, *start, *end, &needle, |address| {
            strings.push(address)
        });
    }
    strings.sort_unstable();
    strings.dedup();
    strings.truncate(MAX_STRINGS);

    let mut found = None;
    for string in strings {
        if found.is_some() {
            break;
        }
        let pointer = (string as u64).to_le_bytes();
        for (start, end) in write_ranges {
            scan_heap(process, *start, *end, &pointer, |site| {
                if found.is_some() || read_u64(process, site) != Some(string as u64) {
                    return;
                }
                let Some(kind) = read_u16(process, site + TYPE) else {
                    return;
                };
                if !(1..=6).contains(&kind) {
                    return;
                }
                let Some(value) = read_u32(process, site + VALUE) else {
                    return;
                };
                if value < 0x100 {
                    found = Some(site);
                }
            });
        }
    }
    found
}

fn request_ffa_retry() {
    let now = Instant::now();
    {
        let Ok(mut next) = FFA_RETRY_AT.lock() else {
            return;
        };
        if next.is_some_and(|at| now < at) {
            return;
        }
        *next = Some(now + FFA_RETRY_INTERVAL);
    }
    if SCANNING.swap(true, Ordering::AcqRel) {
        return;
    }
    let mut thread: libc::pthread_t = 0;
    let result = unsafe {
        libc::pthread_create(
            &mut thread,
            std::ptr::null(),
            ffa_retry_thread,
            std::ptr::null_mut(),
        )
    };
    if result != 0 {
        SCANNING.store(false, Ordering::Release);
        logging::warn(format!("FFA: cannot start convar retry thread ({result})"));
    }
}

extern "C" fn ffa_retry_thread(_: *mut libc::c_void) -> *mut libc::c_void {
    let _live = crate::runtime::LiveThread::new();
    let mut found = Vec::new();
    for attempt in 0..SCAN_ATTEMPTS {
        if let Some(process) = Process::current() {
            found = resolve_cvar_interface(&process, FFA_CVAR, false);
            if !found.is_empty() {
                break;
            }
        }
        if attempt + 1 < SCAN_ATTEMPTS {
            std::thread::sleep(RETRY_DELAY);
        }
    }
    if !found.is_empty() {
        if let Ok(mut stored) = FFA_SITES.lock() {
            *stored = found;
        }
        logging::info("FFA: mp_teammates_are_enemies resolved on retry");
    }
    SCANNING.store(false, Ordering::Release);
    std::ptr::null_mut()
}

/// Starts a fresh scan, e.g. after a map change registered the server convar.
pub fn retry_grenade_camera() -> bool {
    SCAN_DONE.store(false, Ordering::Release);
    if let Ok(mut sites) = FFA_SITES.lock() {
        sites.clear();
    }
    enable_grenade_camera()
}

fn start_scan() {
    if SCAN_DONE.load(Ordering::Acquire) || SCANNING.swap(true, Ordering::AcqRel) {
        return;
    }
    logging::info("convar scanner: resolving the grenade camera, FFA and bloom convars");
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
    let mut resolved = Resolved::default();
    let mut camera_enabled = false;
    for attempt in 0..SCAN_ATTEMPTS {
        let found = resolve_heap();
        if resolved.camera.is_empty() {
            resolved.camera = found.camera;
        }
        if resolved.ffa.is_empty() {
            resolved.ffa = found.ffa;
        }
        if resolved.bloom.is_empty() {
            resolved.bloom = found.bloom;
        }

        // Enable the camera as soon as it is found so FFA probes do not delay
        // it. The FFA convar is only needed for the next snapshot.
        if !camera_enabled && !resolved.camera.is_empty() {
            for site in &resolved.camera {
                set_enabled(*site);
            }
            camera_enabled = true;
        }
        if !resolved.camera.is_empty() && !resolved.ffa.is_empty() {
            break;
        }
        if attempt + 1 < SCAN_ATTEMPTS {
            std::thread::sleep(RETRY_DELAY);
        }
    }

    SCANNING.store(false, Ordering::Release);
    SCAN_DONE.store(true, Ordering::Release);

    if resolved.camera.is_empty() {
        logging::warn(
            "grenade camera: sv_grenade_trajectory_prac_pipreview not found in heap or cvar list",
        );
    } else if let Ok(mut stored) = CAMERA_SITES.lock() {
        *stored = resolved.camera;
        logging::info("grenade camera: sv_grenade_trajectory_prac_pipreview enabled");
    }
    if resolved.ffa.is_empty() {
        logging::warn("FFA: mp_teammates_are_enemies not found in heap or cvar list");
    } else if let Ok(mut stored) = FFA_SITES.lock() {
        *stored = resolved.ffa;
        logging::info("FFA: mp_teammates_are_enemies resolved");
    }
    if resolved.bloom.is_empty() {
        logging::warn("night mode: r_csgo_render_post_bloom_strength not found");
    } else if let Ok(mut stored) = BLOOM_SITES.lock() {
        *stored = resolved.bloom;
        logging::info("night mode: r_csgo_render_post_bloom_strength resolved");
    }
    std::ptr::null_mut()
}

/// Resolves both convars, preferring the engine's registered-convar list and
/// falling back to a heap scan only for the ones it did not find.
fn resolve_heap() -> Resolved {
    let Some(process) = Process::current() else {
        return Resolved::default();
    };

    let mut resolved = Resolved {
        camera: resolve_cvar_interface(&process, CAMERA_CVAR, true),
        ffa: resolve_cvar_interface(&process, FFA_CVAR, false),
        bloom: resolve_cvar_interface(&process, BLOOM_CVAR, false),
    };
    if !resolved.camera.is_empty() && !resolved.ffa.is_empty() && !resolved.bloom.is_empty() {
        return resolved;
    }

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
        return resolved;
    }

    if resolved.camera.is_empty() {
        resolved.camera =
            resolve_heap_name(&process, &read_ranges, &write_ranges, CAMERA_CVAR, true);
    }
    if resolved.ffa.is_empty() {
        resolved.ffa = resolve_heap_name(&process, &read_ranges, &write_ranges, FFA_CVAR, false);
    }
    if resolved.bloom.is_empty() {
        resolved.bloom =
            resolve_heap_name(&process, &read_ranges, &write_ranges, BLOOM_CVAR, false);
    }
    resolved
}

/// Heap fallback for a single convar: find the name string, then every writable
/// pointer to it whose target validates as a live `ConVar`.
fn resolve_heap_name(
    process: &Process,
    read_ranges: &[(usize, usize)],
    write_ranges: &[(usize, usize)],
    name: &str,
    strict: bool,
) -> Vec<usize> {
    let needle = format!("{name}\0").into_bytes();
    let mut strings = Vec::new();
    for (start, end) in read_ranges {
        scan_heap(process, *start, *end, &needle, |address| {
            strings.push(address)
        });
    }
    strings.sort_unstable();
    strings.dedup();
    strings.truncate(MAX_STRINGS);

    let mut sites = Vec::new();
    for string in strings {
        let pointer = (string as u64).to_le_bytes();
        for (start, end) in write_ranges {
            scan_heap(process, *start, *end, &pointer, |site| {
                let site = if strict {
                    validate(process, site, string)
                } else {
                    validate_readonly(process, site, string)
                };
                if let Some(site) = site {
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
fn resolve_cvar_interface(process: &Process, target: &str, strict: bool) -> Vec<usize> {
    let Some(icvar) = cvar_interface(process) else {
        crate::core::logging::debug("convar scanner: CCvar interface is not available yet");
        report_once(0x08, || {
            format!("convar scanner: CCvar interface not resolved while looking for {target}")
        });
        return Vec::new();
    };
    let Some(sites) = cvar_sites(process, icvar, target, strict) else {
        crate::core::logging::debug(format!(
            "convar scanner: CCvar {icvar:#x} list is not readable yet"
        ));
        report_once(0x10, || {
            format!("convar scanner: CCvar {icvar:#x} list is not readable for {target}")
        });
        return Vec::new();
    };
    sites
}

/// Logs an info line once per bit, so a live log shows whether the resolver
/// reached the interface and how many convars it walked.
fn report_once(bit: u8, message: impl FnOnce() -> String) {
    if CVAR_REPORTED.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        logging::info(message());
    }
}

/// Resolves the single `CCvar` (VEngineCvar0) instance. Prefers the stable
/// `g_pCVar` global but also walks the `CreateInterface` registration list, so
/// a moved RVA does not leave FFA resolution permanently broken.
fn cvar_interface(process: &Process) -> Option<usize> {
    if let Some(tier0) = process.find_module(TIER0_MODULE) {
        let base = tier0.base();
        if let Some(icvar) = read_u64(process, base + G_PCVAR_RVA) {
            let icvar = icvar as usize;
            if icvar_sane(process, icvar) {
                return Some(icvar);
            }
            crate::core::logging::debug(format!(
                "convar scanner: g_pCVar object at {icvar:#x} is not a usable CCvar"
            ));
        } else {
            crate::core::logging::debug("convar scanner: g_pCVar is not initialized yet");
        }
    }

    let create = create_interface_address()?;
    for name in ["VEngineCvar0", "VEngineCvar004", "VEngineCvar"] {
        if let Some(icvar) = interface_from_create(process, create, name) {
            return Some(icvar);
        }
    }
    None
}

/// Cheap plausibility check for a `CCvar` pointer: the bucket list/head must be
/// readable and the first registered convar must have a printable name.
fn icvar_sane(process: &Process, icvar: usize) -> bool {
    if icvar == 0 {
        return false;
    }
    let Some(list) = read_u64(process, icvar + CVAR_LIST) else {
        return false;
    };
    let Some(head) = read_u16(process, icvar + CVAR_HEAD) else {
        return false;
    };
    let list = list as usize;
    let head = head as usize;
    if list == 0 || head == usize::from(u16::MAX) || head >= MAX_CVARS {
        return false;
    }
    let Some(address) = list.checked_add(head * CVAR_NODE_SIZE) else {
        return false;
    };
    let Some(var) = read_u64(process, address) else {
        return false;
    };
    if var == 0 {
        return true;
    }
    let Some(name) = read_u64(process, var as usize) else {
        return false;
    };
    read_string(process, name as usize, 160).is_some_and(|text| {
        !text.is_empty() && text.chars().all(|c| c.is_ascii_graphic() || c == ' ')
    })
}

fn create_interface_address() -> Option<usize> {
    let pointer = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"CreateInterface".as_ptr()) };
    if pointer.is_null() {
        crate::core::logging::debug("convar scanner: CreateInterface export was not found");
        return None;
    }
    Some(pointer as usize)
}

/// Decodes the factory function stored in an `InterfaceReg` entry to recover
/// the interface object pointer it returns.
fn interface_from_create(process: &Process, create: usize, name: &str) -> Option<usize> {
    let anchor = create.checked_add(0x10)?;
    let displacement = read_u32(process, anchor.checked_add(0x03)?)? as usize;
    let mut entry = read_u64(
        process,
        anchor.checked_add(0x07)?.checked_add(displacement)?,
    )? as usize;

    for _ in 0..0x1000 {
        if entry == 0 {
            return None;
        }
        let entry_name = read_u64(process, entry.checked_add(0x08)?)? as usize;
        if let Some(text) = read_string(process, entry_name, 128) {
            if text.starts_with(name) {
                let factory = read_u64(process, entry)? as usize;
                let displacement = read_u32(process, factory.checked_add(0x03)?)? as usize;
                return factory.checked_add(0x07)?.checked_add(displacement);
            }
        }
        entry = read_u64(process, entry.checked_add(0x10)?)? as usize;
    }
    None
}

/// Walks the engine convar list and returns every matching `ConVar` pointer.
/// `strict` enables full layout validation; the relaxed path only trusts the
/// registered name, which is what read-only flags like FFA need.
fn cvar_sites(process: &Process, icvar: usize, target: &str, strict: bool) -> Option<Vec<usize>> {
    if icvar == 0 {
        return None;
    }
    let list = read_u64(process, icvar.checked_add(CVAR_LIST)?)? as usize;
    let mut index = read_u16(process, icvar.checked_add(CVAR_HEAD)?)? as usize;
    if list == 0 || index == usize::from(u16::MAX) || index >= MAX_CVARS {
        return None;
    }
    if !target.is_empty() {
        crate::core::logging::debug(format!(
            "convar scanner: walking convars from CCvar {icvar:#x} list {list:#x} head {index}"
        ));
    }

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
        if var == 0 || target.is_empty() {
            continue;
        }
        let Some(name) = read_u64(process, var) else {
            continue;
        };
        let name = name as usize;
        let Some(text) = read_string(process, name, 160) else {
            continue;
        };
        if text == target {
            let site = if strict {
                validate(process, var, name)
            } else {
                validate_readonly(process, var, name)
            };
            match site {
                Some(site) => sites.push(site),
                None => crate::core::logging::info(format!(
                    "convar scanner: found {target} in cvar list but its layout did not validate"
                )),
            }
        }
    }
    if !target.is_empty() {
        let bit = if target == CAMERA_CVAR {
            0x01
        } else if target == FFA_CVAR {
            0x02
        } else {
            0x20
        };
        report_once(bit, || {
            format!(
                "convar scanner: walked {walked} convars, found {} matching sites for {target}",
                sites.len()
            )
        });
    }
    Some(sites)
}

/// Validation used for read-only convars whose help/type/flags layout differs
/// between builds: the registered name pointer must match and the value must
/// still be a boolean. Float convars (such as the bloom strength override,
/// default `-1`) are accepted when the type says float and the value is finite.
/// Requiring a plausible value keeps the relaxed path from accepting unrelated
/// memory that merely contains the name pointer.
fn validate_readonly(process: &Process, site: usize, string: usize) -> Option<usize> {
    if read_u64(process, site + NAME)? != string as u64 {
        return None;
    }
    let kind = read_u32(process, site + TYPE)?;
    let raw = read_u64(process, site + VALUE)?;
    if kind & 0xffff == 7 {
        let value = f32::from_bits(raw as u32);
        return value.is_finite().then_some(site);
    }
    let value = raw as u32 as i32;
    (value == 0 || value == 1).then_some(site)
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
    fn validates_a_float_readonly_node() {
        let name = b"r_csgo_render_post_bloom_strength\0";
        let help = b"Overrides the post-processing bloom strength\0";
        let node = node(name.as_ptr(), help.as_ptr(), 7, (-1.0f32).to_bits() as u64);
        let site = node.0.as_ptr() as usize;
        let process = Process::current().unwrap();
        assert_eq!(
            validate_readonly(&process, site, name.as_ptr() as usize),
            Some(site)
        );
    }

    #[test]
    fn walks_the_linked_cvar_list() {
        let name = b"sv_grenade_trajectory_prac_pipreview\0";
        let help = b"Shows grenade trajectory practice picture-in-picture preview\0";
        let node = node(name.as_ptr(), help.as_ptr(), 0, 0);

        let mut icvar = Box::new([0u8; 0x60]);
        let mut list = Box::new([0u8; 0x20]);
        let icvar_base = icvar.as_mut_ptr() as usize;
        let list_base = list.as_mut_ptr() as usize;
        unsafe {
            platform::write(icvar_base + CVAR_LIST, list_base as u64);
            platform::write(icvar_base + CVAR_HEAD, 0u16);
            platform::write(list_base, node.0.as_ptr() as u64);
            platform::write(list_base + CVAR_NEXT, u16::MAX);
        }

        let process = Process::current().unwrap();
        assert_eq!(
            cvar_sites(&process, icvar_base, CAMERA_CVAR, true),
            Some(vec![node.0.as_ptr() as usize])
        );
        assert_eq!(
            cvar_sites(&process, icvar_base, FFA_CVAR, false),
            Some(Vec::new())
        );
    }

    #[test]
    fn decodes_the_cvar_interface_from_create_interface() {
        let mut block = Box::new([0u8; 0x200]);
        let base = block.as_mut_ptr() as usize;
        let name = b"VEngineCvar0\0";
        let name_ptr = base + 0x180;
        let create = base;
        let anchor = base + 0x10;
        let head = base + 0x30;
        let entry = base + 0x40;
        let factory = base + 0x80;
        let icvar = base + 0xc0;
        unsafe {
            std::ptr::copy_nonoverlapping(name.as_ptr(), name_ptr as *mut u8, name.len());
            platform::write(anchor + 3, (head - (anchor + 7)) as u32);
            platform::write(head, entry as u64);
            platform::write(entry, factory as u64);
            platform::write(entry + 8, name_ptr as u64);
            platform::write(entry + 0x10, 0u64);
            platform::write(factory + 3, (icvar - (factory + 7)) as u32);
        }

        let process = Process::current().unwrap();
        assert_eq!(
            interface_from_create(&process, create, "VEngineCvar0"),
            Some(icvar)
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

    #[test]
    fn only_deathmatch_counts_as_ffa() {
        assert!(deathmatch(1, 2));
        assert!(!deathmatch(1, 1));
        assert!(!deathmatch(0, 2));
        assert!(!deathmatch(1, 0));
        assert!(!deathmatch(0, 0));
    }

    #[test]
    fn combines_game_mode_and_convar() {
        assert_eq!(combine_ffa(None, None), None);
        assert_eq!(combine_ffa(Some(true), None), Some(true));
        assert_eq!(combine_ffa(Some(false), None), Some(false));
        assert_eq!(combine_ffa(None, Some(true)), Some(true));
        assert_eq!(combine_ffa(None, Some(false)), Some(false));
        assert_eq!(combine_ffa(Some(true), Some(false)), Some(true));
        assert_eq!(combine_ffa(Some(false), Some(true)), Some(true));
        assert_eq!(combine_ffa(Some(false), Some(false)), Some(false));
    }

    #[test]
    fn decodes_a_matchmaking_convar_ref() {
        let name = b"game_mode\0";
        let data = node(name.as_ptr(), b"help\0".as_ptr(), 3, 2);
        let data_base = data.0.as_ptr() as usize;

        let mut reference = Box::new([0u8; 0x10]);
        let reference_base = reference.as_mut_ptr() as usize;
        unsafe {
            platform::write(reference_base + CONVAR_REF_DATA, data_base as u64);
        }

        let process = Process::current().unwrap();
        assert_eq!(
            read_convar_ref(&process, reference_base, GAME_MODE_CVAR),
            Some(data_base)
        );
        assert_eq!(
            read_convar_ref(&process, reference_base, GAME_TYPE_CVAR),
            None
        );
    }

    #[test]
    fn finds_an_integer_convar_by_name() {
        let mut block = Box::new([0u8; 0x100]);
        let base = block.as_mut_ptr() as usize;
        let name = b"game_type\0";
        let site = base + 0x40;
        unsafe {
            std::ptr::copy_nonoverlapping(name.as_ptr(), base as *mut u8, name.len());
            platform::write(site + NAME, base as u64);
            platform::write(site + TYPE, 3u32);
            platform::write(site + FLAGS, 0u64);
            platform::write(site + VALUE, 2u32);
        }

        let process = Process::current().unwrap();
        let range = [(base, base + 0x100)];
        assert_eq!(
            find_int_convar(&process, &range, &range, GAME_TYPE_CVAR),
            Some(site)
        );
        assert_eq!(
            find_int_convar(&process, &range, &range, GAME_MODE_CVAR),
            None
        );
    }
}
