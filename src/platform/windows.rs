//! Windows implementation of the platform layer.
//!
//! Only `kernel32`/`psapi` are used, no external crates. Module size is read
//! through `GetModuleInformation`, which is enough for pattern scanning.

use std::ffi::c_void;
use std::path::PathBuf;

use super::{Module, Protection, Segment};

#[repr(C)]
struct ModuleInfo {
    base: *mut c_void,
    size: u32,
    entry: *mut c_void,
}

#[repr(C)]
struct MemoryBasicInformation {
    base_address: *mut c_void,
    allocation_base: *mut c_void,
    allocation_protect: u32,
    _partition_padding: u32,
    region_size: usize,
    state: u32,
    protect: u32,
    kind: u32,
    _padding: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn ReadProcessMemory(
        process: *mut c_void,
        address: *const c_void,
        buffer: *mut c_void,
        size: usize,
        read: *mut usize,
    ) -> i32;
    fn VirtualQueryEx(
        process: *mut c_void,
        address: *const c_void,
        info: *mut MemoryBasicInformation,
        size: usize,
    ) -> usize;
    fn GetModuleFileNameW(module: *mut c_void, filename: *mut u16, size: u32) -> u32;
    fn GetCurrentProcess() -> *mut c_void;
    fn VirtualProtect(address: *mut c_void, size: usize, new_protect: u32, old: *mut u32) -> i32;
    fn VirtualQuery(
        address: *const c_void,
        info: *mut MemoryBasicInformation,
        size: usize,
    ) -> usize;
}

#[link(name = "psapi")]
extern "system" {
    fn EnumProcessModulesEx(
        process: *mut c_void,
        modules: *mut *mut c_void,
        size: u32,
        needed: *mut u32,
        filter: u32,
    ) -> i32;
    fn GetModuleBaseNameW(
        process: *mut c_void,
        module: *mut c_void,
        name: *mut u16,
        size: u32,
    ) -> u32;
    fn GetModuleFileNameExW(
        process: *mut c_void,
        module: *mut c_void,
        filename: *mut u16,
        size: u32,
    ) -> u32;
    fn GetModuleInformation(
        process: *mut c_void,
        module: *mut c_void,
        info: *mut ModuleInfo,
        size: u32,
    ) -> i32;
}

const PAGE_NOACCESS: u32 = 0x01;
const PAGE_READONLY: u32 = 0x02;
const PAGE_READWRITE: u32 = 0x04;
const PAGE_WRITECOPY: u32 = 0x08;
const PAGE_EXECUTE_READ: u32 = 0x20;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;
const PAGE_EXECUTE_WRITECOPY: u32 = 0x80;
const PAGE_GUARD: u32 = 0x100;
const MEM_COMMIT: u32 = 0x1000;

const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
const PROCESS_VM_READ: u32 = 0x0010;
const LIST_MODULES_ALL: u32 = 0x03;

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn is_unreadable_protect(protect: u32) -> bool {
    protect & PAGE_GUARD != 0
        || protect == PAGE_NOACCESS
        || protect
            & (PAGE_READONLY
                | PAGE_READWRITE
                | PAGE_WRITECOPY
                | PAGE_EXECUTE_READ
                | PAGE_EXECUTE_READWRITE
                | PAGE_EXECUTE_WRITECOPY)
            == 0
}

pub(super) fn find_module(name: &str) -> Option<Module> {
    let name_wide = wide(name);

    unsafe {
        let handle = GetModuleHandleW(name_wide.as_ptr());
        if handle.is_null() {
            return None;
        }

        let mut info = ModuleInfo {
            base: std::ptr::null_mut(),
            size: 0,
            entry: std::ptr::null_mut(),
        };
        if GetModuleInformation(
            GetCurrentProcess(),
            handle,
            &mut info,
            std::mem::size_of::<ModuleInfo>() as u32,
        ) == 0
        {
            return None;
        }

        let mut buffer = [0u16; 512];
        let length = GetModuleFileNameW(handle, buffer.as_mut_ptr(), buffer.len() as u32) as usize;
        let path = if length > 0 {
            PathBuf::from(String::from_utf16_lossy(&buffer[..length]))
        } else {
            PathBuf::from(name)
        };

        let base = info.base as usize;
        let size = info.size as usize;
        if base == 0 || size == 0 {
            return None;
        }

        Some(Module::new(
            name.to_owned(),
            path,
            vec![Segment {
                start: base,
                end: base + size,
            }],
        ))
    }
}

pub(super) fn is_readable(address: usize, len: usize) -> bool {
    if address == 0 {
        return false;
    }
    let Some(end) = address.checked_add(len) else {
        return false;
    };

    let mut cursor = address;
    unsafe {
        while cursor < end {
            let mut info = std::mem::zeroed::<MemoryBasicInformation>();
            let written = VirtualQuery(
                cursor as *const c_void,
                &mut info,
                std::mem::size_of::<MemoryBasicInformation>(),
            );
            if written == 0 {
                return false;
            }
            if info.state != MEM_COMMIT || is_unreadable_protect(info.protect) {
                return false;
            }
            let region_end = cursor.saturating_add(info.region_size);
            if region_end <= cursor {
                return false;
            }
            cursor = region_end;
        }
    }
    true
}

fn process_segments(process: *mut c_void, base: usize, size: usize) -> Vec<Segment> {
    let mut segments = Vec::new();
    let end = base.saturating_add(size);
    let mut cursor = base;

    unsafe {
        while cursor < end {
            let mut info = std::mem::zeroed::<MemoryBasicInformation>();
            let written = VirtualQueryEx(
                process,
                cursor as *const c_void,
                &mut info,
                std::mem::size_of::<MemoryBasicInformation>(),
            );
            if written == 0 {
                break;
            }
            let region_size = info.region_size;
            if region_size == 0 {
                break;
            }
            let region_end = cursor.saturating_add(region_size).min(end);
            if info.state == MEM_COMMIT && !is_unreadable_protect(info.protect) {
                segments.push(Segment {
                    start: cursor,
                    end: region_end,
                });
            }
            cursor = cursor.saturating_add(region_size);
        }
    }

    segments
}

/// Another process on the machine, opened with `OpenProcess`.
pub(super) struct Process {
    handle: *mut c_void,
    pid: u32,
}

impl Process {
    pub(super) fn current() -> Option<Self> {
        Self::attach(std::process::id()).ok()
    }

    pub(super) fn attach(pid: u32) -> Result<Self, String> {
        if pid == 0 {
            return Err("invalid pid 0".to_owned());
        }

        let handle = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid) };
        if handle.is_null() {
            return Err(format!(
                "cannot open process {pid} (try running as administrator)"
            ));
        }

        Ok(Self { handle, pid })
    }

    pub(super) fn pid(&self) -> u32 {
        self.pid
    }

    pub(super) fn read(&self, address: usize, buffer: &mut [u8]) -> bool {
        if buffer.is_empty() {
            return true;
        }
        let mut read = 0usize;
        unsafe {
            ReadProcessMemory(
                self.handle,
                address as *const c_void,
                buffer.as_mut_ptr() as *mut c_void,
                buffer.len(),
                &mut read,
            ) != 0
                && read == buffer.len()
        }
    }

    pub(super) fn find_module(&self, name: &str) -> Option<Module> {
        let entry_size = std::mem::size_of::<*mut c_void>();
        let mut modules: Vec<*mut c_void> = vec![std::ptr::null_mut(); 1024];
        let mut needed = 0u32;

        unsafe {
            let mut listed = EnumProcessModulesEx(
                self.handle,
                modules.as_mut_ptr(),
                (modules.len() * entry_size) as u32,
                &mut needed,
                LIST_MODULES_ALL,
            );
            if listed == 0 {
                return None;
            }

            let required = needed as usize / entry_size;
            if required > modules.len() {
                modules.resize(required, std::ptr::null_mut());
                listed = EnumProcessModulesEx(
                    self.handle,
                    modules.as_mut_ptr(),
                    (modules.len() * entry_size) as u32,
                    &mut needed,
                    LIST_MODULES_ALL,
                );
                if listed == 0 {
                    return None;
                }
            }

            let count = (needed as usize / entry_size).min(modules.len());
            for &module in &modules[..count] {
                let mut name_buffer = [0u16; 260];
                let name_length = GetModuleBaseNameW(
                    self.handle,
                    module,
                    name_buffer.as_mut_ptr(),
                    name_buffer.len() as u32,
                ) as usize;
                if name_length == 0 {
                    continue;
                }
                let base_name = String::from_utf16_lossy(&name_buffer[..name_length]);
                if !base_name.eq_ignore_ascii_case(name) {
                    continue;
                }

                let mut info = ModuleInfo {
                    base: std::ptr::null_mut(),
                    size: 0,
                    entry: std::ptr::null_mut(),
                };
                if GetModuleInformation(
                    self.handle,
                    module,
                    &mut info,
                    std::mem::size_of::<ModuleInfo>() as u32,
                ) == 0
                {
                    return None;
                }

                let mut path_buffer = [0u16; 512];
                let path_length = GetModuleFileNameExW(
                    self.handle,
                    module,
                    path_buffer.as_mut_ptr(),
                    path_buffer.len() as u32,
                ) as usize;
                let path = if path_length > 0 {
                    PathBuf::from(String::from_utf16_lossy(&path_buffer[..path_length]))
                } else {
                    PathBuf::from(name)
                };

                let base = info.base as usize;
                let size = info.size as usize;
                if base == 0 || size == 0 {
                    return None;
                }

                let segments = process_segments(self.handle, base, size);
                if segments.is_empty() {
                    return None;
                }

                return Some(Module::new(name.to_owned(), path, segments));
            }
        }

        None
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                CloseHandle(self.handle);
            }
        }
    }
}

pub(super) fn page_size() -> usize {
    4096
}

pub(super) fn protect(address: usize, len: usize, protection: Protection) -> bool {
    if address == 0 || len == 0 {
        return false;
    }

    let new_protect = match protection {
        Protection::ReadOnly => PAGE_READONLY,
        Protection::ReadWrite => PAGE_READWRITE,
        Protection::ReadExecute => PAGE_EXECUTE_READ,
        Protection::ReadWriteExecute => PAGE_EXECUTE_READWRITE,
    };

    let mut old = 0u32;
    unsafe { VirtualProtect(address as *mut c_void, len, new_protect, &mut old) != 0 }
}
