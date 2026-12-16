//! Platform abstraction.
//!
//! ebolb runs *inside* the game process, so "platform memory" simply means
//! raw pointers into our own address space plus the OS helpers needed to find
//! modules and change page protections.
//!
//! `linux.rs` implements the OS-specific part; everything else uses the small
//! API below.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as imp;

/// Requested page protection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protection {
    ReadOnly,
    ReadWrite,
    ReadExecute,
    ReadWriteExecute,
}

/// A contiguous readable region of a loaded module.
#[derive(Clone, Copy, Debug)]
pub struct Segment {
    pub start: usize,
    pub end: usize,
    pub writable: bool,
    pub file_backed: bool,
}

impl Segment {
    pub fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    pub fn contains(&self, address: usize) -> bool {
        address >= self.start && address < self.end
    }
}

/// A module loaded into the current process.
#[derive(Clone)]
pub struct Module {
    name: String,
    path: PathBuf,
    segments: Vec<Segment>,
}

impl Module {
    pub(crate) fn new(name: String, path: PathBuf, mut segments: Vec<Segment>) -> Self {
        segments.sort_by_key(|segment| segment.start);
        Self {
            name,
            path,
            segments,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Lowest loaded address (the ELF/PE load base).
    pub fn base(&self) -> usize {
        self.segments
            .first()
            .map(|segment| segment.start)
            .unwrap_or(0)
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    pub fn contains(&self, address: usize) -> bool {
        self.segments
            .iter()
            .any(|segment| segment.contains(address))
    }

    /// Borrow the mapped bytes of a segment. The module must stay loaded.
    pub unsafe fn segment_bytes(&self, segment: &Segment) -> &[u8] {
        if segment.len() == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(segment.start as *const u8, segment.len())
        }
    }
}

/// A process whose memory can be read: the current one or another process on
/// the machine (used by the `ebolb-diag` CLI).
pub struct Process {
    imp: imp::Process,
}

impl Process {
    /// Opens the current process.
    pub fn current() -> Option<Self> {
        imp::Process::current().map(|imp| Self { imp })
    }

    /// Opens `pid` for reading.
    pub fn attach(pid: u32) -> Result<Self, String> {
        imp::Process::attach(pid).map(|imp| Self { imp })
    }

    pub fn pid(&self) -> u32 {
        self.imp.pid()
    }

    /// Reads exactly `buffer.len()` bytes. Returns false on partial reads,
    /// unreadable pages or a dead process.
    pub fn read(&self, address: usize, buffer: &mut [u8]) -> bool {
        self.imp.read(address, buffer)
    }

    /// Finds a loaded module by file name in the target process.
    pub fn find_module(&self, name: &str) -> Option<Module> {
        self.imp.find_module(name)
    }

    /// Sorted, merged readable ranges of the target process (one snapshot).
    pub fn readable_ranges(&self) -> Vec<(usize, usize)> {
        self.imp.readable_ranges().unwrap_or_default()
    }
}

/// How long a positive module lookup is reused. Module mappings only change on
/// load/unload, and the hot paths (`is_ffa`, input, chams) ask for the same
/// already-loaded client modules every tick.
const MODULE_CACHE_TTL: Duration = Duration::from_secs(1);
/// Missing modules are retried sooner because startup waits for them.
const MODULE_MISS_TTL: Duration = Duration::from_millis(250);

type ModuleCache = Mutex<Option<HashMap<String, (Instant, Option<Module>)>>>;
static MODULE_CACHE: ModuleCache = Mutex::new(None);

/// Finds a module by file name (`libclient.so`, ...).
///
/// `/proc/self/maps` is parsed on a cache miss only: reading and parsing the
/// whole mapping table used to cost milliseconds when `is_ffa` did it on every
/// snapshot.
pub fn find_module(name: &str) -> Option<Module> {
    let now = Instant::now();
    let mut cache = MODULE_CACHE
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let cache = cache.get_or_insert_with(HashMap::new);
    if let Some((at, module)) = cache.get(name) {
        let ttl = if module.is_some() {
            MODULE_CACHE_TTL
        } else {
            MODULE_MISS_TTL
        };
        if now.duration_since(*at) < ttl {
            return module.clone();
        }
    }
    let module = imp::find_module(name);
    cache.insert(name.to_owned(), (now, module.clone()));
    module
}

/// Checks that `[address, address + len)` is mapped readable.
pub fn is_readable(address: usize, len: usize) -> bool {
    imp::is_readable(address, len)
}

/// True while the process's main thread still exists.
///
/// The main thread's TID equals the PID. If the game ends its main thread
/// (`pthread_exit`) while detached library threads are still running, the
/// process would otherwise linger. The forced-exit watchdog uses this to detect
/// that the game is gone.
pub fn main_thread_alive() -> bool {
    imp::main_thread_alive()
}

type RangeCache = std::sync::Mutex<Option<(std::time::Instant, Arc<Vec<(usize, usize)>>)>>;

fn cached_ranges(
    cache: &RangeCache,
    refresh: impl FnOnce() -> Vec<(usize, usize)>,
) -> Arc<Vec<(usize, usize)>> {
    let mut guard = cache.lock().unwrap_or_else(|error| error.into_inner());
    if let Some((at, ranges)) = guard.as_ref() {
        if at.elapsed() < std::time::Duration::from_secs(1) {
            return Arc::clone(ranges);
        }
    }

    let ranges = Arc::new(refresh());
    *guard = Some((std::time::Instant::now(), Arc::clone(&ranges)));
    ranges
}

/// Writable anonymous/heap mappings of the current process, sorted and merged.
///
/// Used by the convar resolver: the live `ConVar` nodes are allocated on the
/// heap, not in module data.
pub fn heap_ranges() -> Vec<(usize, usize)> {
    imp::heap_ranges().unwrap_or_default()
}

/// Cached snapshot of the readable mappings (refreshed once per second).
///
/// Pointers read out of game structures can be stale, or come from a layout
/// that changed with a game update. Validating them against this snapshot
/// before dereferencing is what keeps a wrong pointer from raising SIGSEGV in
/// the game process.
///
/// The snapshot is shared behind an [`Arc`]: hot paths validate many addresses
/// per frame, and cloning the range list on every check used to dominate the
/// night-mode tick.
pub fn readable_ranges() -> Arc<Vec<(usize, usize)>> {
    static CACHE: RangeCache = std::sync::Mutex::new(None);
    cached_ranges(&CACHE, || imp::readable_ranges().unwrap_or_default())
}

/// Cached snapshot of the writable mappings (refreshed once per second).
pub fn writable_ranges() -> Arc<Vec<(usize, usize)>> {
    static CACHE: RangeCache = std::sync::Mutex::new(None);
    cached_ranges(&CACHE, || imp::writable_ranges().unwrap_or_default())
}

/// Cached snapshot of the executable mappings (refreshed once per second).
pub fn executable_ranges() -> Arc<Vec<(usize, usize)>> {
    static CACHE: RangeCache = std::sync::Mutex::new(None);
    cached_ranges(&CACHE, || imp::executable_ranges().unwrap_or_default())
}

/// True when `[address, address + len)` is inside one readable range.
/// `ranges` must be sorted and non-overlapping, as returned by
/// [`readable_ranges`].
pub fn contains_readable(ranges: &[(usize, usize)], address: usize, len: usize) -> bool {
    let Some(end) = address.checked_add(len) else {
        return false;
    };
    if address == 0 {
        return false;
    }
    let index = ranges.partition_point(|(start, _)| *start <= address);
    if index == 0 {
        return false;
    }
    ranges[index - 1].1 >= end
}

pub fn page_size() -> usize {
    imp::page_size()
}

/// Reads a `Copy` value from an arbitrary address. Returns `None` for a null
/// address. The caller is responsible for the address being readable.
pub unsafe fn read<T: Copy>(address: usize) -> Option<T> {
    if address == 0 {
        return None;
    }
    Some(std::ptr::read_unaligned(address as *const T))
}

/// Reads a non-null pointer-sized value.
pub unsafe fn read_ptr(address: usize) -> Option<usize> {
    read::<usize>(address).filter(|value| *value != 0)
}

/// Reads a NUL-terminated string, stopping at the first unmapped byte.
/// Returns `None` for a null address or an empty string.
pub fn read_cstring(address: usize, max: usize) -> Option<String> {
    if address == 0 {
        return None;
    }

    let ranges = readable_ranges();
    let mut bytes = Vec::with_capacity(32);
    for offset in 0..max {
        let current = address.checked_add(offset)?;
        if !contains_readable(&ranges, current, 1) {
            return None;
        }
        let byte = unsafe { read::<u8>(current)? };
        if byte == 0 {
            break;
        }
        bytes.push(byte);
    }

    (!bytes.is_empty()).then(|| String::from_utf8_lossy(&bytes).into_owned())
}

/// Writes a `Copy` value to an arbitrary address.
pub unsafe fn write<T: Copy>(address: usize, value: T) -> bool {
    if address == 0 {
        return false;
    }
    std::ptr::write_unaligned(address as *mut T, value);
    true
}

/// Changes page protection of the range covering `address..address + len`.
pub unsafe fn protect(address: usize, len: usize, protection: Protection) -> bool {
    imp::protect(address, len, protection)
}

/// Anonymous RWX allocation for a small code trampoline.
pub fn alloc_executable(len: usize) -> Option<usize> {
    imp::alloc_executable(len)
}

/// Allocates RWX memory within ±2 GiB of `target` so a 32-bit relative branch
/// from a module to the trampoline can reach it.
pub fn alloc_executable_near(target: usize, len: usize) -> Option<usize> {
    imp::alloc_executable_near(target, len)
}
