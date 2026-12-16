//! Linux implementation of the platform layer.

use std::ffi::c_void;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::sync::OnceLock;

use super::{Module, Protection, Segment};

extern "C" {
    fn mprotect(addr: *mut c_void, len: usize, prot: i32) -> i32;
    fn munmap(addr: *mut c_void, len: usize) -> i32;
    fn mmap(
        addr: *mut c_void,
        len: usize,
        prot: i32,
        flags: i32,
        fd: i32,
        offset: i64,
    ) -> *mut c_void;
    fn sysconf(name: i32) -> i64;
}

const PROT_READ: i32 = 0x1;
const PROT_WRITE: i32 = 0x2;
const PROT_EXEC: i32 = 0x4;
const MAP_PRIVATE: i32 = 0x02;
const MAP_ANONYMOUS: i32 = 0x20;
const MAP_FIXED_NOREPLACE: i32 = 0x10_0000;
const SC_PAGESIZE: i32 = 30;

/// How far from a patched instruction the trampoline may be placed and still
/// be reachable by a 32-bit relative branch. Kept below 2 GiB for margin.
const RELATIVE_REACH: usize = 0x7000_0000;

struct Mapping {
    start: usize,
    end: usize,
    readable: bool,
    writable: bool,
    executable: bool,
}

fn parse_maps() -> Option<Vec<Mapping>> {
    parse_maps_path("/proc/self/maps")
}

fn parse_maps_path(path: &str) -> Option<Vec<Mapping>> {
    let maps = std::fs::read_to_string(path).ok()?;
    let mut mappings = Vec::new();

    for line in maps.lines() {
        // start-end perms offset device inode [path]
        let mut fields = line.split_whitespace();
        let Some(range) = fields.next() else { continue };
        let Some(perms) = fields.next() else { continue };
        let Some((start, end)) = range.split_once('-') else {
            continue;
        };
        let (Ok(start), Ok(end)) = (
            usize::from_str_radix(start, 16),
            usize::from_str_radix(end, 16),
        ) else {
            continue;
        };

        mappings.push(Mapping {
            start,
            end,
            readable: perms.starts_with('r'),
            writable: perms.contains('w'),
            executable: perms.contains('x'),
        });
    }

    Some(mappings)
}

/// Splits a maps line into path and mapping range (used by `find_module`).
fn split_maps_line(line: &str) -> Option<(Mapping, Option<String>)> {
    let mut fields = line.split_whitespace();
    let range = fields.next()?;
    let perms = fields.next()?;
    let _offset = fields.next()?;
    let _device = fields.next()?;
    let _inode = fields.next()?;
    let path = fields.collect::<Vec<_>>().join(" ");
    let path = path
        .strip_suffix(" (deleted)")
        .map(str::to_owned)
        .unwrap_or(path);

    let (start, end) = range.split_once('-')?;
    let start = usize::from_str_radix(start, 16).ok()?;
    let end = usize::from_str_radix(end, 16).ok()?;

    Some((
        Mapping {
            start,
            end,
            readable: perms.starts_with('r'),
            writable: perms.contains('w'),
            executable: perms.contains('x'),
        },
        if path.is_empty() { None } else { Some(path) },
    ))
}

fn module_from_maps(name: &str, maps: &str) -> Option<Module> {
    let entries: Vec<(Mapping, Option<String>)> =
        maps.lines().filter_map(split_maps_line).collect();

    let mut segments = Vec::new();
    let mut path = None;
    let mut matched = false;
    let mut last_end = 0usize;

    for (mapping, file) in &entries {
        let Some(file) = file else { continue };
        let file_path = std::path::Path::new(file);
        if file_path.file_name().and_then(|name| name.to_str()) != Some(name) {
            continue;
        }

        matched = true;
        if mapping.readable {
            segments.push(Segment {
                start: mapping.start,
                end: mapping.end,
                writable: mapping.writable,
                file_backed: true,
            });
            last_end = last_end.max(mapping.end);
        }
        path.get_or_insert_with(|| file_path.to_path_buf());
    }

    if !matched {
        return None;
    }

    // `.bss` (and other memsz > filesz tails) is an anonymous mapping that the
    // kernel places directly after the module's last file-backed segment. It
    // carries no path, so it is not matched above; without it the globals the
    // aimbot needs (`CCSGOInput`) would be invisible to `segments()`.
    if last_end != 0 {
        for (mapping, file) in &entries {
            if file.is_some() || !mapping.readable || mapping.start != last_end {
                continue;
            }
            segments.push(Segment {
                start: mapping.start,
                end: mapping.end,
                writable: mapping.writable,
                file_backed: false,
            });
            last_end = mapping.end;
        }
    }

    (segments.len() > 0).then(|| {
        Module::new(
            name.to_owned(),
            path.unwrap_or_else(|| std::path::PathBuf::from(name)),
            segments,
        )
    })
}

pub(super) fn find_module(name: &str) -> Option<Module> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    module_from_maps(name, &maps)
}

/// Another process on the same machine, read through `/proc/<pid>/mem`.
///
/// Opening `/proc/<pid>/mem` and reading other processes requires the same
/// user (and ptrace permissions, depending on `kernel.yama.ptrace_scope`).
pub(super) struct Process {
    pid: u32,
    mem: File,
}

impl Process {
    pub(super) fn current() -> Option<Self> {
        Self::attach(std::process::id()).ok()
    }

    pub(super) fn attach(pid: u32) -> Result<Self, String> {
        if pid == 0 {
            return Err("invalid pid 0".to_owned());
        }
        let process_dir = format!("/proc/{pid}");
        if !std::path::Path::new(&process_dir).exists() {
            return Err(format!("process {pid} does not exist"));
        }

        let mem_path = format!("{process_dir}/mem");
        let mem = File::open(&mem_path).map_err(|error| {
            format!("cannot open {mem_path}: {error} (same user? check kernel.yama.ptrace_scope)")
        })?;

        Ok(Self { pid, mem })
    }

    pub(super) fn pid(&self) -> u32 {
        self.pid
    }

    pub(super) fn read(&self, address: usize, buffer: &mut [u8]) -> bool {
        if buffer.is_empty() {
            return true;
        }
        match self.mem.read_at(buffer, address as u64) {
            Ok(read) => read == buffer.len(),
            Err(_) => false,
        }
    }

    pub(super) fn find_module(&self, name: &str) -> Option<Module> {
        let maps = std::fs::read_to_string(format!("/proc/{}/maps", self.pid)).ok()?;
        module_from_maps(name, &maps)
    }

    /// Sorted, merged readable ranges of the target process.
    pub(super) fn readable_ranges(&self) -> Option<Vec<(usize, usize)>> {
        let mappings = parse_maps_path(&format!("/proc/{}/maps", self.pid))?;
        let mut ranges: Vec<(usize, usize)> = mappings
            .iter()
            .filter(|mapping| mapping.readable)
            .map(|mapping| (mapping.start, mapping.end))
            .collect();
        ranges.sort_unstable();

        let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
        for (start, end) in ranges {
            match merged.last_mut() {
                Some(last) if start <= last.1 => last.1 = last.1.max(end),
                _ => merged.push((start, end)),
            }
        }
        Some(merged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_reads_own_module() {
        let executable = std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
        let name = executable.file_name().unwrap().to_str().unwrap();

        let process = Process::attach(std::process::id()).unwrap();
        let module = process
            .find_module(name)
            .expect("test binary should be mapped in its own process");

        let mut magic = [0u8; 4];
        assert!(process.read(module.base(), &mut magic));
        assert_eq!(&magic, b"\x7fELF");
        assert!(!module.segments().is_empty());
    }

    #[test]
    fn main_thread_is_alive_in_this_process() {
        assert!(main_thread_alive());
    }

    #[test]
    fn allocates_executable_memory_within_branch_reach() {
        let target = alloc_executable_near as *const () as usize;
        let memory = alloc_executable_near(target, 32).expect("near allocation");
        let distance = memory.abs_diff(target);
        assert!(distance <= RELATIVE_REACH);
        assert!(is_readable(memory, 32));
        // The mapping is meant for a rel32 branch, not just any address.
        assert!((memory as i64 - target as i64).unsigned_abs() <= i32::MAX as u64);
        unsafe { munmap(memory as *mut c_void, 32) };
    }

    #[test]
    fn anonymous_tail_is_not_file_backed() {
        let maps = "\
555555554000-555555555000 r--p 00000000 fd:01 1 /tmp/libfoo.so
555555555000-555555556000 r-xp 00001000 fd:01 1 /tmp/libfoo.so
555555556000-555555557000 rw-p 00002000 fd:01 1 /tmp/libfoo.so
555555557000-555555558000 rw-p 00000000 00:00 0
";
        let module = module_from_maps("libfoo.so", maps).unwrap();
        let flagged: Vec<bool> = module
            .segments()
            .iter()
            .map(|segment| segment.file_backed)
            .collect();
        assert_eq!(flagged, [true, true, true, false]);
    }
}

/// Writable anonymous mappings (`[heap]`, malloc arenas, etc.), excluding
/// thread stacks and kernel helper mappings. Sorted and merged.
pub(super) fn heap_ranges() -> Option<Vec<(usize, usize)>> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    let mut ranges = Vec::new();
    for line in maps.lines() {
        let Some((mapping, path)) = split_maps_line(line) else {
            continue;
        };
        if !mapping.readable || !mapping.writable {
            continue;
        }
        let heap = match path.as_deref() {
            None => true,
            Some(path) => {
                path == "[heap]"
                    || (path.starts_with('[')
                        && !path.starts_with("[stack")
                        && !path.starts_with("[vvar")
                        && !path.starts_with("[vdso")
                        && !path.starts_with("[vsyscall"))
            }
        };
        if heap {
            ranges.push((mapping.start, mapping.end));
        }
    }
    ranges.sort_unstable();

    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    Some(merged)
}

/// Sorted, merged readable ranges of the current process.
pub(super) fn readable_ranges() -> Option<Vec<(usize, usize)>> {
    let mappings = parse_maps()?;
    let mut ranges: Vec<(usize, usize)> = mappings
        .iter()
        .filter(|mapping| mapping.readable)
        .map(|mapping| (mapping.start, mapping.end))
        .collect();
    ranges.sort_unstable();

    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    Some(merged)
}

/// Sorted, merged writable ranges of the current process.
pub(super) fn writable_ranges() -> Option<Vec<(usize, usize)>> {
    let mappings = parse_maps()?;
    let mut ranges: Vec<(usize, usize)> = mappings
        .iter()
        .filter(|mapping| mapping.writable)
        .map(|mapping| (mapping.start, mapping.end))
        .collect();
    ranges.sort_unstable();

    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    Some(merged)
}

/// Sorted, merged executable ranges of the current process.
pub(super) fn executable_ranges() -> Option<Vec<(usize, usize)>> {
    let mappings = parse_maps()?;
    let mut ranges: Vec<(usize, usize)> = mappings
        .iter()
        .filter(|mapping| mapping.executable)
        .map(|mapping| (mapping.start, mapping.end))
        .collect();
    ranges.sort_unstable();

    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    Some(merged)
}

/// True while the process's main thread is still alive.
///
/// The main thread always has TID == PID. When only detached library threads
/// remain, `/proc/self/task/<pid>` disappears while the process lives on.
pub(super) fn main_thread_alive() -> bool {
    let main_tid = std::process::id();
    std::path::Path::new(&format!("/proc/self/task/{main_tid}")).exists()
}

pub(super) fn is_readable(address: usize, len: usize) -> bool {
    if address == 0 {
        return false;
    }
    let end = match address.checked_add(len) {
        Some(end) => end,
        None => return false,
    };

    let Some(mappings) = parse_maps() else {
        return false;
    };

    let mut cursor = address;
    for mapping in &mappings {
        if cursor >= end {
            return true;
        }
        if cursor < mapping.start || cursor >= mapping.end {
            continue;
        }
        if !mapping.readable {
            return false;
        }
        cursor = mapping.end;
    }

    cursor >= end
}

pub(super) fn page_size() -> usize {
    static PAGE_SIZE: OnceLock<usize> = OnceLock::new();
    *PAGE_SIZE.get_or_init(|| unsafe {
        let size = sysconf(SC_PAGESIZE);
        if size > 0 {
            size as usize
        } else {
            4096
        }
    })
}

pub(super) fn alloc_executable(len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let address = unsafe {
        mmap(
            std::ptr::null_mut(),
            len,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if address.is_null() || address as isize == -1 {
        None
    } else {
        Some(address as usize)
    }
}

/// Allocates executable memory within `RELATIVE_REACH` of `target`.
///
/// A call-site patch (`call rel32`) can only reach ±2 GiB, while this library
/// is usually mapped far away from the game modules. The trampoline therefore
/// has to live near the patched instruction. Gaps are found in
/// `/proc/self/maps` and reserved with `MAP_FIXED_NOREPLACE`, so a racing
/// allocation or an unmapped-but-reserved range cannot be clobbered.
pub(super) fn alloc_executable_near(target: usize, len: usize) -> Option<usize> {
    if target == 0 || len == 0 {
        return None;
    }
    let page = page_size();
    let len = (len + page - 1) & !(page - 1);
    let low = target.saturating_sub(RELATIVE_REACH).max(page);
    let high = target.saturating_add(RELATIVE_REACH);
    if high <= low {
        return None;
    }

    let mut occupied: Vec<(usize, usize)> = parse_maps()?
        .into_iter()
        .filter_map(|mapping| {
            let start = mapping.start.max(low);
            let end = mapping.end.min(high);
            (start < end).then_some((start, end))
        })
        .collect();
    occupied.sort_unstable();

    let mut candidates = Vec::new();
    let mut cursor = (low + page - 1) & !(page - 1);
    for (start, end) in occupied {
        let candidate = (cursor + page - 1) & !(page - 1);
        if start > candidate && start - candidate >= len {
            candidates.push(candidate);
        }
        cursor = cursor.max(end);
    }
    let candidate = (cursor + page - 1) & !(page - 1);
    if high > candidate && high - candidate >= len {
        candidates.push(candidate);
    }

    candidates.sort_by_key(|start| start.abs_diff(target));
    for candidate in candidates {
        let address = unsafe {
            mmap(
                candidate as *mut c_void,
                len,
                PROT_READ | PROT_WRITE | PROT_EXEC,
                MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE,
                -1,
                0,
            )
        };
        if address.is_null() || address as isize == -1 {
            continue;
        }
        let actual = address as usize;
        if actual == candidate {
            return Some(actual);
        }
        // The kernel ignored the hint (an old kernel without
        // MAP_FIXED_NOREPLACE). The result is useless for a near branch.
        unsafe { munmap(address, len) };
    }
    None
}

pub(super) fn protect(address: usize, len: usize, protection: Protection) -> bool {
    if address == 0 || len == 0 {
        return false;
    }

    let page = page_size();
    let start = address & !(page - 1);
    let end = match address.checked_add(len) {
        Some(end) => end,
        None => return false,
    };
    let end = (end + page - 1) & !(page - 1);

    let prot = match protection {
        Protection::ReadOnly => PROT_READ,
        Protection::ReadWrite => PROT_READ | PROT_WRITE,
        Protection::ReadExecute => PROT_READ | PROT_EXEC,
        Protection::ReadWriteExecute => PROT_READ | PROT_WRITE | PROT_EXEC,
    };

    unsafe { mprotect(start as *mut c_void, end - start, prot) == 0 }
}
