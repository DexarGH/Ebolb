//! Platform abstraction.
//!
//! Osiris runs *inside* the game process, so "platform memory" simply means
//! raw pointers into our own address space plus the OS helpers needed to find
//! modules and change page protections.
//!
//! The module is split into `linux.rs` / `windows.rs`; everything else uses
//! the small API below.

use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as imp;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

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
/// the machine (used by the `osiris-diag` CLI).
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
}

/// Finds a module by file name (`libclient.so`, `client.dll`, ...).
pub fn find_module(name: &str) -> Option<Module> {
    imp::find_module(name)
}

/// Checks that `[address, address + len)` is mapped readable.
pub fn is_readable(address: usize, len: usize) -> bool {
    imp::is_readable(address, len)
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
