//! Prints a signature report for a running CS2 process.
//!
//! The tool attaches read-only to the game, scans the requested module for
//! every signature in [`ebolb::cs2::SPECS`], counts occurrences and resolves
//! the result exactly like the injected runtime does. Use `--all` after a game
//! update to scan every module in [`ebolb::cs2::catalog`] at once (client,
//! scenesystem, panorama, schemasystem, particles), and `--list` to print the complete
//! signature catalog and fallback offsets without attaching to the game.
//!
//! ```text
//! ebolb-diag --pid 12345
//! ebolb-diag --pid 12345 --all
//! ebolb-diag --pid 12345 --all --json
//! ebolb-diag --pid 12345 --module libclient.so --json
//! ebolb-diag --self --module libc.so.6
//! ebolb-diag --list
//! ```
//!
//! Exit codes: `0` all signatures resolved, `2` at least one required
//! signature missing, `1` usage or I/O error.

use std::process::ExitCode;

use ebolb::cs2::catalog::{self, ModuleId};
use ebolb::cs2::{Diagnostics, SpecEntry};
use ebolb::pattern::{MemSegment, Op, Resolved};
use ebolb::platform::{Module, Process, Segment};

struct Args {
    pid: Option<u32>,
    self_process: bool,
    module: String,
    json: bool,
    cvars: bool,
    schema: bool,
    scene: bool,
    all: bool,
    list: bool,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            pid: None,
            self_process: false,
            module: ebolb::build::CLIENT_MODULE.to_owned(),
            json: false,
            cvars: false,
            schema: false,
            scene: false,
            all: false,
            list: false,
        }
    }
}

fn usage() -> String {
    format!(
        "ebolb-diag — signature report for a running game process\n\
         \n\
         Usage: ebolb-diag --pid <PID> [--module <NAME>] [--json]\n\
         \x20      ebolb-diag --pid <PID> --all [--json]\n\
         \x20      ebolb-diag --pid <PID> --cvars\n\
         \x20      ebolb-diag --pid <PID> --schema\n\
         \x20      ebolb-diag --pid <PID> --scene\n\
         \x20      ebolb-diag --self [--module <NAME>] [--json]\n\
         \x20      ebolb-diag --list\n\
         \n\
         Options:\n\
         \x20 --pid <PID>      process id to inspect (read-only)\n\
         \x20 --self          inspect this process (smoke test / debugging)\n\
         \x20 --module <NAME> module file name (default: {})\n\
         \x20 --all           scan every module in the signature catalog\n\
         \x20 --list          print the signature catalog and fallback offsets\n\
         \x20 --cvars         resolve the night-mode light cvars (read-only)\n\
         \x20 --schema        print the live lighting/scene schema fields\n\
         \x20 --scene         dump live CAggregateSceneObject fields (night-mode walls)\n\
         \x20 --json          machine-readable output\n\
         \x20 -h, --help      show this help\n\
         \n\
         Exit codes: 0 all signatures resolved, 2 missing signatures, 1 error.",
        ebolb::build::CLIENT_MODULE
    )
}

fn parse_args() -> Result<Option<Args>, String> {
    let mut args = Args::default();
    let mut iterator = std::env::args().skip(1);

    while let Some(argument) = iterator.next() {
        match argument.as_str() {
            "--pid" => {
                let value = iterator
                    .next()
                    .ok_or_else(|| "--pid requires a value".to_owned())?;
                args.pid = Some(
                    value
                        .parse::<u32>()
                        .map_err(|error| format!("invalid pid '{value}': {error}"))?,
                );
            }
            "--self" => args.self_process = true,
            "--module" => {
                args.module = iterator
                    .next()
                    .ok_or_else(|| "--module requires a value".to_owned())?;
            }
            "--json" => args.json = true,
            "--cvars" => args.cvars = true,
            "--schema" => args.schema = true,
            "--scene" => args.scene = true,
            "--all" => args.all = true,
            "--list" => args.list = true,
            "-h" | "--help" => return Ok(None),
            other => return Err(format!("unknown argument '{other}'")),
        }
    }

    if !args.list && args.pid.is_none() && !args.self_process {
        return Err("specify --pid <PID>, --self or --list".to_owned());
    }

    Ok(Some(args))
}

fn read_module(process: &Process, module: &Module) -> Result<Vec<(Segment, Vec<u8>)>, String> {
    let mut buffers = Vec::with_capacity(module.segments().len());

    for segment in module.segments() {
        let mut bytes = vec![0u8; segment.len()];
        if !process.read(segment.start, &mut bytes) {
            return Err(format!(
                "cannot read {:#x}..{:#x} in process {}",
                segment.start,
                segment.end,
                process.pid()
            ));
        }
        buffers.push((*segment, bytes));
    }

    Ok(buffers)
}

/// Resolves `Op::Get` pointers from the module image itself, so globals held in
/// a later segment (e.g. `vphys_world`, `SchemaSystem`) are found even when an
/// earlier segment starts below the address. A result outside every segment is
/// `None`.
fn read_pointer(buffers: &[(Segment, Vec<u8>)], address: usize) -> Option<usize> {
    for (segment, bytes) in buffers {
        let Some(offset) = address.checked_sub(segment.start) else {
            continue;
        };
        let Some(end) = offset.checked_add(std::mem::size_of::<usize>()) else {
            continue;
        };
        let Some(value) = bytes.get(offset..end) else {
            continue;
        };
        return Some(usize::from_le_bytes(value.try_into().ok()?));
    }
    None
}

const CVAR_MODULES: [&str; 2] = ["libclient.so", "libengine2.so"];
const CVARS: [&str; 2] = ["r_directlighting", "r_indirectlighting"];
const DEFAULT_VALUE_STRING: usize = 0x08;
const VALUE_OFFSET: usize = 0x1c;
const TIER0_MODULE: &str = "libtier0.so";
const G_PCVAR_RVA: usize = 0x50d688;
const CCVAR_VTABLE_RVA: usize = 0x4ac818;

fn bytes_at(buffers: &[(Segment, Vec<u8>)], address: usize, len: usize) -> Option<&[u8]> {
    let end = address.checked_add(len)?;
    for (segment, bytes) in buffers {
        if address >= segment.start && end <= segment.end {
            let offset = address - segment.start;
            return bytes.get(offset..offset + len);
        }
    }
    None
}

fn writable_bytes_at(buffers: &[(Segment, Vec<u8>)], address: usize, len: usize) -> Option<&[u8]> {
    let end = address.checked_add(len)?;
    for (segment, bytes) in buffers {
        if segment.writable && address >= segment.start && end <= segment.end {
            let offset = address - segment.start;
            return bytes.get(offset..offset + len);
        }
    }
    None
}

fn read_u64_at(buffers: &[(Segment, Vec<u8>)], address: usize) -> Option<u64> {
    let bytes = bytes_at(buffers, address, 8)?;
    Some(u64::from_le_bytes(bytes.try_into().ok()?))
}

fn read_u8_at(buffers: &[(Segment, Vec<u8>)], address: usize) -> Option<u8> {
    bytes_at(buffers, address, 1).map(|bytes| bytes[0])
}

fn read_u64_process(process: &Process, address: usize) -> Option<u64> {
    let mut buffer = [0u8; 8];
    process
        .read(address, &mut buffer)
        .then(|| u64::from_le_bytes(buffer))
}

fn read_u32_process(process: &Process, address: usize) -> Option<u32> {
    let mut buffer = [0u8; 4];
    process
        .read(address, &mut buffer)
        .then(|| u32::from_le_bytes(buffer))
}

fn read_cstring_process(process: &Process, address: usize, max: usize) -> Option<String> {
    if address == 0 {
        return None;
    }
    let mut bytes = Vec::new();
    for offset in 0..max {
        let mut byte = [0u8; 1];
        if !process.read(address.checked_add(offset)?, &mut byte) {
            return None;
        }
        if byte[0] == 0 {
            break;
        }
        bytes.push(byte[0]);
    }
    if bytes.is_empty() {
        return None;
    }
    String::from_utf8(bytes)
        .ok()
        .filter(|text| text.chars().all(|c| c.is_ascii_graphic() || c == ' '))
}

/// First index of `needle` in `haystack`.
fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    let first = needle[0];
    let last_start = haystack.len() - needle.len();
    let mut index = 0;
    while index <= last_start {
        let offset = haystack[index..=last_start]
            .iter()
            .position(|byte| *byte == first)?;
        let at = index + offset;
        if haystack[at..at + needle.len()] == *needle {
            return Some(at);
        }
        index = at + 1;
    }
    None
}

/// Address of the NUL-terminated `name` inside the module's readable data.
fn find_name(buffers: &[(Segment, Vec<u8>)], name: &str) -> Option<usize> {
    let needle = name.as_bytes();
    for (segment, bytes) in buffers {
        if bytes.len() < needle.len() + 1 {
            continue;
        }
        let mut start = 0;
        while let Some(index) = find_bytes(&bytes[start..], needle) {
            let at = start + index;
            if bytes.get(at + needle.len()) == Some(&0) {
                return Some(segment.start + at);
            }
            start = at + 1;
        }
    }
    None
}

/// Validates a `ConVar` candidate: the struct must point at a numeric default
/// string and its value must still be the shipped `1.0`.
fn validate_candidate(
    buffers: &[(Segment, Vec<u8>)],
    site: usize,
    string: usize,
) -> Option<(usize, f32)> {
    if read_u64_at(buffers, site)? != string as u64 {
        return None;
    }
    let default_string = read_u64_at(buffers, site.checked_add(DEFAULT_VALUE_STRING)?)?;
    if default_string == 0 {
        return None;
    }
    let first = read_u8_at(buffers, default_string as usize)?;
    if !(first.is_ascii_digit() || first == b'-' || first == b'.') {
        return None;
    }

    let value = site.checked_add(VALUE_OFFSET)?;
    let bytes = writable_bytes_at(buffers, value, std::mem::size_of::<f32>())?;
    let original = f32::from_le_bytes(bytes.try_into().ok()?);
    if !original.is_finite() || (original - 1.0).abs() > 1e-6 {
        return None;
    }
    Some((value, original))
}

struct MapRange {
    start: usize,
    end: usize,
    writable: bool,
    path: Option<String>,
}

const HEAP_STEP: usize = 4 << 20;

fn process_maps(process: &Process) -> Vec<MapRange> {
    let path = format!("/proc/{}/maps", process.pid());
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };

    let mut ranges = Vec::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 5 {
            continue;
        }
        let Some((start, end)) = fields[0].split_once('-') else {
            continue;
        };
        let (Ok(start), Ok(end)) = (
            usize::from_str_radix(start, 16),
            usize::from_str_radix(end, 16),
        ) else {
            continue;
        };
        ranges.push(MapRange {
            start,
            end,
            writable: fields[1].contains('w'),
            path: (fields.len() > 5).then(|| fields[5..].join(" ")),
        });
    }
    ranges
}

/// Anonymous or `[heap]` memory. The string copies and `ConVar` objects live
/// there; module data and thread stacks are skipped.
fn is_heap_range(range: &MapRange) -> bool {
    if !range.writable || range.start >= range.end {
        return false;
    }
    match range.path.as_deref() {
        None => true,
        Some(path) => {
            path == "[heap]"
                || (path.starts_with('[')
                    && !path.starts_with("[stack")
                    && !path.starts_with("[vvar")
                    && !path.starts_with("[vdso")
                    && !path.starts_with("[vsyscall"))
        }
    }
}

/// Read-only scan for `needle` in one mapping, in chunks so a multi-gigabyte
/// heap never has to be resident at once.
fn scan_heap(process: &Process, range: &MapRange, needle: &[u8], mut visit: impl FnMut(usize)) {
    if needle.is_empty() {
        return;
    }
    let len = range.end - range.start;
    let overlap = needle.len() - 1;
    let chunk = (HEAP_STEP + overlap).min(len);
    let mut buffer = vec![0u8; chunk];
    let mut offset = 0;

    while offset < len {
        let take = (HEAP_STEP + overlap).min(len - offset);
        let bytes = &mut buffer[..take];
        if !process.read(range.start + offset, bytes) {
            break;
        }
        let mut from = 0;
        while let Some(index) = find_bytes(&bytes[from..], needle) {
            visit(range.start + offset + from + index);
            from += index + 1;
        }
        if take < HEAP_STEP + overlap {
            break;
        }
        offset += HEAP_STEP;
    }
}

struct HeapCvar {
    value: usize,
    value_text: String,
    kind: &'static str,
    flags: u64,
    help: String,
}

/// Validates a heap pointer to the cvar name. The node stores the help string
/// at `+0x20`, a type word at `+0x28` and the value at `+0x58`.
fn describe_heap_cvar(process: &Process, site: usize, string: usize) -> Option<HeapCvar> {
    if read_u64_process(process, site)? != string as u64 {
        return None;
    }
    let help_ptr = read_u64_process(process, site.checked_add(0x20)?)?;
    let help = read_cstring_process(process, help_ptr as usize, 160)?;
    if help.is_empty() {
        return None;
    }

    let kind = read_u32_process(process, site.checked_add(0x28)?)?;
    let raw = read_u64_process(process, site.checked_add(0x58)?)?;
    let (kind, value_text) = if kind & 0xffff == 7 {
        ("float", format!("{}f", f32::from_bits(raw as u32)))
    } else {
        ("int", format!("{}", raw as u32 as i32))
    };
    let flags = read_u64_process(process, site.checked_add(0x30)?).unwrap_or(0);
    Some(HeapCvar {
        value: site + 0x58,
        value_text,
        kind,
        flags,
        help,
    })
}

/// Engine `ConVarRef`s in `.bss` cache a pointer to the live node. That pointer
/// changes per launch, but the ref itself sits at a stable RVA, so the client
/// can follow it without scanning the heap.
fn static_ref_rvas(process: &Process, node: usize) -> Vec<usize> {
    let Some(module) = process.find_module("libengine2.so") else {
        return Vec::new();
    };
    let Ok(buffers) = read_module(process, &module) else {
        return Vec::new();
    };
    let needle = (node as u64).to_le_bytes();
    let mut rvas = Vec::new();
    for (segment, bytes) in &buffers {
        if !segment.writable {
            continue;
        }
        let mut start = 0;
        while let Some(index) = find_bytes(&bytes[start..], &needle) {
            rvas.push(segment.start + start + index - module.base());
            start += index + 1;
        }
    }
    rvas
}

/// Finds the live cvar node on the heap. The name is duplicated into the heap
/// string table, so searching for the module string (as the client used to do)
/// can never match.
fn report_heap_cvars(process: &Process, found: &mut usize) {
    let ranges: Vec<MapRange> = process_maps(process)
        .into_iter()
        .filter(is_heap_range)
        .collect();
    if ranges.is_empty() {
        return;
    }

    for name in CVARS {
        let needle = format!("{name}\0").into_bytes();
        let mut strings = Vec::new();
        for range in &ranges {
            scan_heap(process, range, &needle, |address| strings.push(address));
        }

        for string in strings {
            let pointer = (string as u64).to_le_bytes();
            for range in &ranges {
                scan_heap(process, range, &pointer, |site| {
                    if let Some(cvar) = describe_heap_cvar(process, site, string) {
                        *found += 1;
                        println!(
                            "  {name}: node {site:#x} value {:#x} = {} ({}) flags={:#x} help={:?}",
                            cvar.value, cvar.value_text, cvar.kind, cvar.flags, cvar.help
                        );
                        let refs = static_ref_rvas(process, site);
                        if !refs.is_empty() {
                            let refs: Vec<String> =
                                refs.iter().map(|rva| format!("{rva:#x}")).collect();
                            println!("    static ref RVA: {}", refs.join(", "));
                        }
                    }
                });
            }
        }
    }
}

fn report_cvars(process: &Process) -> ExitCode {
    println!("process {}", process.pid());
    let mut found = 0;

    for module_name in CVAR_MODULES {
        let Some(module) = process.find_module(module_name) else {
            println!("\n{module_name}: not loaded");
            continue;
        };
        println!("\n{module_name}  base {:#x}", module.base());
        let buffers = match read_module(process, &module) {
            Ok(buffers) => buffers,
            Err(error) => {
                println!("  cannot read module: {error}");
                continue;
            }
        };

        for name in CVARS {
            let Some(string) = find_name(&buffers, name) else {
                println!("  {name}: name string not found");
                continue;
            };
            let needle = (string as u64).to_le_bytes();
            let mut matches = 0;
            for (segment, bytes) in &buffers {
                if !segment.writable {
                    continue;
                }
                let mut start = 0;
                while let Some(index) = find_bytes(&bytes[start..], &needle) {
                    let at = start + index;
                    let site = segment.start + at;
                    if let Some((value, original)) = validate_candidate(&buffers, site, string) {
                        matches += 1;
                        found += 1;
                        println!(
                            "  {name}: name {string:#x} cvar {site:#x} value {value:#x} current={original}"
                        );
                    }
                    start = at + 1;
                }
            }
            if matches == 0 {
                println!("  {name}: name {string:#x}, no validated cvar");
            }
        }
    }

    println!("\nheap:");
    report_heap_cvars(process, &mut found);

    if let Some(tier0) = process.find_module(TIER0_MODULE) {
        let base = tier0.base();
        let site = base.wrapping_add(G_PCVAR_RVA);
        match read_u64_process(process, site) {
            Some(icvar) if icvar != 0 => {
                let vtable = read_u64_process(process, icvar as usize).unwrap_or(0);
                println!(
                    "\n{TIER0_MODULE}: g_pCVar {site:#x} -> {icvar:#x} vtable {vtable:#x} (RVA {:#x}, expected {CCVAR_VTABLE_RVA:#x})",
                    vtable.wrapping_sub(base as u64)
                );
            }
            _ => println!("\n{TIER0_MODULE}: g_pCVar at {site:#x} is not readable"),
        }
    } else {
        println!("\n{TIER0_MODULE}: not loaded");
    }

    if found == 0 {
        ExitCode::from(2)
    } else {
        ExitCode::SUCCESS
    }
}

fn op_name(op: Op) -> &'static str {
    match op {
        Op::None => "address",
        Op::Read => "offset",
        Op::ReadI8 => "offset_i8",
        Op::Abs(_) => "abs",
        Op::Get => "ptr",
        Op::AbsGet(_) => "abs_ptr",
    }
}

/// Prints every signature and the hardcoded fallback offsets, without
/// attaching to the game. This is the inventory used to plan a game-update
/// pass.
fn print_catalog() {
    let entries = catalog::entries();
    println!("signature catalog ({} entries)", entries.len());
    println!("{:<20} {:<28} {:<9} {}", "module", "name", "op", "pattern");
    for module in ModuleId::ALL {
        for entry in entries.iter().filter(|entry| entry.module == module) {
            println!(
                "{:<20} {:<28} {:<9} {}",
                module.name(),
                entry.name,
                op_name(entry.spec.op),
                entry.spec.text
            );
        }
    }

    let offsets = catalog::fallback_offsets();
    println!();
    println!("fallback offsets ({} entries)", offsets.len());
    println!("{:<10} {:<44} {}", "group", "name", "value");
    for offset in offsets {
        println!(
            "{:<10} {:<44} {:#x}",
            offset.group, offset.name, offset.value
        );
    }
}

const SCENE_MODULE: &str = "libscenesystem.so";
const AGGREGATE_TYPE: &str = "CAggregateSceneObject";
const MAX_AGGREGATE_RECORDS: usize = 64;
const MAX_SCENE_OBJECTS: usize = 24;

fn read_bytes_process(process: &Process, address: usize, len: usize) -> Option<Vec<u8>> {
    let mut buffer = vec![0u8; len];
    if process.read(address, &mut buffer) {
        Some(buffer)
    } else {
        None
    }
}

fn cstring_in_buffers(
    buffers: &[(Segment, Vec<u8>)],
    address: usize,
    max: usize,
) -> Option<String> {
    let mut bytes = Vec::new();
    for index in 0..max {
        let address = address.checked_add(index)?;
        let byte = *bytes_at(buffers, address, 1)?.first()?;
        if byte == 0 {
            break;
        }
        bytes.push(byte);
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Matches an Itanium RTTI name such as `21CAggregateSceneObject` exactly.
///
/// A plain `contains` would also accept `25CAggregateSceneObjectDesc`, whose
/// vtable would then be picked instead of the aggregate's.
fn rtti_name_matches(name: &str, type_name: &str) -> bool {
    if name == type_name {
        return true;
    }
    match name.strip_suffix(type_name) {
        Some(prefix) => {
            !prefix.is_empty()
                && prefix.bytes().all(|byte| byte.is_ascii_digit())
                && prefix.parse::<usize>() == Ok(type_name.len())
        }
        None => false,
    }
}

fn scene_vtable_matches(
    buffers: &[(Segment, Vec<u8>)],
    vtable: usize,
    type_name: &str,
) -> bool {
    let Some(offset_to_top) = vtable.checked_sub(2 * std::mem::size_of::<usize>()) else {
        return false;
    };
    if read_u64_at(buffers, offset_to_top) != Some(0) {
        return false;
    }
    let Some(typeinfo_address) = vtable.checked_sub(std::mem::size_of::<usize>()) else {
        return false;
    };
    let Some(typeinfo) = read_u64_at(buffers, typeinfo_address) else {
        return false;
    };
    let Ok(typeinfo) = usize::try_from(typeinfo) else {
        return false;
    };
    let Some(name_address) = typeinfo.checked_add(std::mem::size_of::<usize>()) else {
        return false;
    };
    let Some(name) = read_u64_at(buffers, name_address) else {
        return false;
    };
    let Ok(name) = usize::try_from(name) else {
        return false;
    };
    cstring_in_buffers(buffers, name, 128)
        .map(|name| rtti_name_matches(&name, type_name))
        .unwrap_or(false)
}

/// Locates the primary vtable of `type_name` through Itanium RTTI.
///
/// The type name string is stored with a decimal length prefix (`21CAggregate…
/// `), so the pointer to the bare name is tried with a few leading-byte
/// prefixes, exactly like the in-process `chams_hook` resolver.
fn find_type_vtable(buffers: &[(Segment, Vec<u8>)], type_name: &str) -> Option<usize> {
    let needle = type_name.as_bytes();
    let mut names = Vec::new();
    for (segment, bytes) in buffers {
        let mut start = 0;
        while let Some(offset) = find_bytes(&bytes[start..], needle) {
            names.push(segment.start + start + offset);
            start += offset + 1;
        }
    }

    for name in names {
        for prefix in 0..=4usize {
            let Some(name_address) = name.checked_sub(prefix) else {
                continue;
            };
            let needle = (name_address as u64).to_le_bytes();
            for (segment, bytes) in buffers {
                let Some(last) = bytes.len().checked_sub(std::mem::size_of::<usize>()) else {
                    continue;
                };
                for offset in (0..=last).step_by(std::mem::size_of::<usize>()) {
                    if bytes[offset..offset + std::mem::size_of::<usize>()] != needle {
                        continue;
                    }
                    let Some(typeinfo) =
                        (segment.start + offset).checked_sub(std::mem::size_of::<usize>())
                    else {
                        continue;
                    };
                    let typeinfo_word = (typeinfo as u64).to_le_bytes();
                    for (data_segment, data) in buffers {
                        let Some(data_last) =
                            data.len().checked_sub(std::mem::size_of::<usize>())
                        else {
                            continue;
                        };
                        for data_offset in (0..=data_last).step_by(std::mem::size_of::<usize>()) {
                            if data[data_offset..data_offset + std::mem::size_of::<usize>()]
                                != typeinfo_word
                            {
                                continue;
                            }
                            let Some(vtable) = (data_segment.start + data_offset)
                                .checked_add(std::mem::size_of::<usize>())
                            else {
                                continue;
                            };
                            if scene_vtable_matches(buffers, vtable, type_name) {
                                return Some(vtable);
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn hex_bytes(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 3);
    for (index, byte) in bytes.iter().enumerate() {
        if index > 0 {
            text.push(' ');
        }
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

fn dump_aggregate_vector(
    process: &Process,
    object: usize,
    count_offset: usize,
    data_offset: usize,
    stride: usize,
) {
    let Some(count_address) = object.checked_add(count_offset) else {
        return;
    };
    let Some(data_address) = object.checked_add(data_offset) else {
        return;
    };
    let count = read_u32_process(process, count_address).unwrap_or(0);
    let data = read_u64_process(process, data_address).unwrap_or(0);
    let plausible = count > 0
        && count <= 1_000_000
        && data != 0
        && read_bytes_process(process, data as usize, 1).is_some();
    let suffix = if plausible { "" } else { " (unused)" };
    println!(
        "  vec count@{count_offset:#x}={count} data@{data_offset:#x}={data:#x}{suffix}"
    );
    if !plausible {
        return;
    }
    let records = (count as usize).min(MAX_AGGREGATE_RECORDS);
    let Some(len) = records.checked_mul(stride) else {
        return;
    };
    let Some(bytes) = read_bytes_process(process, data as usize, len) else {
        println!("    unreadable");
        return;
    };
    println!("    rec0({stride:#x}): {}", hex_bytes(&bytes[..stride]));
    let mut bright = String::new();
    for offset in 0..stride {
        let mut histogram = [0u32; 256];
        let mut min = u8::MAX;
        let mut max = 0u8;
        for record in 0..records {
            let value = bytes[record * stride + offset];
            histogram[value as usize] += 1;
            min = min.min(value);
            max = max.max(value);
        }
        let (mode, _) = histogram
            .iter()
            .enumerate()
            .max_by_key(|(_, count)| **count)
            .unwrap();
        let mode = mode as u8;
        if mode >= 0xf0 && min >= 0x80 {
            bright.push_str(&format!(
                " +{offset:#04x}:min={min:#04x},max={max:#04x},mode={mode:#04x}"
            ));
        }
    }
    if !bright.is_empty() {
        println!("    bright offsets:{bright}");
    }
}

/// Dumps live `CAggregateSceneObject` instances for night-mode wall tinting.
///
/// The Windows layout (`m_nCount` `+0x120`, `m_pData` `+0x128`, stride `0x44`)
/// does not match this Linux build. The tool locates the real vtable through
/// RTTI, scans the heap for objects that start with it and prints every
/// candidate vector (count/data/stride) plus a per-byte histogram, so the
/// per-instance colour offset can be read from a live game instead of guessed.
fn report_scene(process: &Process) -> ExitCode {
    let Some(module) = process.find_module(SCENE_MODULE) else {
        eprintln!(
            "error: {SCENE_MODULE} is not loaded in process {}",
            process.pid()
        );
        return ExitCode::from(2);
    };
    let buffers = match read_module(process, &module) {
        Ok(buffers) => buffers,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    let Some(vtable) = find_type_vtable(&buffers, AGGREGATE_TYPE) else {
        eprintln!("error: {AGGREGATE_TYPE} vtable not found in {SCENE_MODULE}");
        return ExitCode::from(2);
    };
    println!(
        "{AGGREGATE_TYPE} vtable = {vtable:#x} (base {:#x}, rva {:#x})",
        module.base(),
        vtable.wrapping_sub(module.base())
    );

    let needle = (vtable as u64).to_le_bytes();
    let mut objects = Vec::new();
    for range in process_maps(process) {
        if !is_heap_range(&range) {
            continue;
        }
        scan_heap(process, &range, &needle, |site| {
            if read_u64_process(process, site) == Some(vtable as u64) {
                objects.push(site);
            }
        });
    }
    objects.sort_unstable();
    objects.dedup();
    println!("found {} {AGGREGATE_TYPE} object(s)", objects.len());

    for (index, &object) in objects.iter().take(MAX_SCENE_OBJECTS).enumerate() {
        println!();
        println!("obj {index} {object:#x}");
        let Some(render_address) = object.checked_add(0x100) else {
            continue;
        };
        let render = read_u64_process(process, render_address).unwrap_or(0);
        let flags = if render != 0 {
            read_u32_process(process, (render as usize).wrapping_add(0x1c)).unwrap_or(0)
        } else {
            0
        };
        println!("  +0x100={render:#x} flags+0x1c={flags:#x}");
        for (count_offset, data_offset, stride) in [
            (0x120usize, 0x128usize, 0x44usize),
            (0x138, 0x140, 0x38),
            (0x150, 0x158, 0x50),
            (0x1d8, 0x1e0, 0x44),
            (0x1f0, 0x1f8, 0x44),
        ] {
            dump_aggregate_vector(process, object, count_offset, data_offset, stride);
        }
        let Some(alt_address) = object.checked_add(0x184) else {
            continue;
        };
        println!(
            "  +0x184={}",
            read_u32_process(process, alt_address).unwrap_or(0)
        );
    }

    ExitCode::SUCCESS
}

/// Prints the live lighting/scene schema fields from `libschemasystem.so`.
///
/// Read-only: it resolves the schema system with the same signature the runtime
/// uses and walks the target's class table. Fields are sorted by offset.
fn report_schema(process: &Process) -> ExitCode {
    let Some(module) = process.find_module("libschemasystem.so") else {
        eprintln!(
            "error: libschemasystem.so is not loaded in process {}",
            process.pid()
        );
        return ExitCode::from(2);
    };
    let buffers = match read_module(process, &module) {
        Ok(buffers) => buffers,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    let segments: Vec<MemSegment<'_>> = buffers
        .iter()
        .map(|(segment, bytes)| MemSegment {
            start: segment.start,
            bytes,
        })
        .collect();
    let specs: Vec<SpecEntry> = catalog::entries_for(ModuleId::SchemaSystem)
        .iter()
        .map(|entry| entry.as_spec_entry())
        .collect();
    let diagnostics =
        Diagnostics::collect_with(module.name(), module.base(), &segments, &specs, |address| {
            read_pointer(&buffers, address)
        });
    let schema_system = diagnostics
        .reports
        .iter()
        .find(|report| report.name == "schema_system")
        .and_then(|report| match report.resolved {
            Some(Resolved::Address(address)) => Some(address),
            _ => None,
        });
    let Some(schema_system) = schema_system else {
        eprintln!("error: schema_system signature did not resolve");
        return ExitCode::from(2);
    };
    let attached = match Process::attach(process.pid()) {
        Ok(process) => process,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    let classes =
        ebolb::cs2::schema::lighting_classes_remote(std::sync::Arc::new(attached), schema_system);
    if classes.is_empty() {
        eprintln!("error: no lighting/scene classes in the live schema");
        return ExitCode::from(2);
    }
    for (class, fields) in classes {
        println!("{class}");
        for (field, offset) in fields {
            println!("  {field:<48} +{offset:#x}");
        }
    }
    ExitCode::SUCCESS
}

/// Scans every module in the catalog and reports missing/ambiguous patterns.
fn report_all(process: &Process, json: bool) -> ExitCode {
    let mut json_reports = Vec::new();
    let mut missing_required = Vec::new();

    for module_id in ModuleId::ALL {
        let Some(module) = process.find_module(module_id.name()) else {
            if json {
                continue;
            }
            println!("\n{}: not loaded", module_id.name());
            continue;
        };

        let buffers = match read_module(process, &module) {
            Ok(buffers) => buffers,
            Err(error) => {
                eprintln!("error: {error}");
                return ExitCode::from(1);
            }
        };
        let segments: Vec<MemSegment<'_>> = buffers
            .iter()
            .map(|(segment, bytes)| MemSegment {
                start: segment.start,
                bytes,
            })
            .collect();

        let entries = catalog::entries_for(module_id);
        let specs: Vec<SpecEntry> = entries.iter().map(|entry| entry.as_spec_entry()).collect();
        let diagnostics =
            Diagnostics::collect_with(module.name(), module.base(), &segments, &specs, |address| {
                read_pointer(&buffers, address)
            });

        for (entry, report) in entries.iter().zip(&diagnostics.reports) {
            if entry.required && report.resolved.is_none() {
                missing_required.push(format!("{}:{}", module_id.name(), entry.name));
            }
        }

        if json {
            json_reports.push(diagnostics.json());
        } else {
            println!();
            println!("{} ({})", module.name(), module.path().display());
            print!("{}", diagnostics.table());
            let missing = diagnostics.missing();
            if !missing.is_empty() {
                println!("\nmissing: {}", missing.join(", "));
            }
            let duplicates = diagnostics.duplicates();
            if !duplicates.is_empty() {
                println!("ambiguous (multiple matches): {}", duplicates.join(", "));
            }
        }
    }

    if json {
        println!("[{}]", json_reports.join(","));
    }

    if missing_required.is_empty() {
        ExitCode::SUCCESS
    } else {
        eprintln!(
            "\nrequired signatures missing: {}",
            missing_required.join(", ")
        );
        ExitCode::from(2)
    }
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(Some(args)) => args,
        Ok(None) => {
            println!("{}", usage());
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("error: {error}\n\n{}", usage());
            return ExitCode::from(1);
        }
    };

    if args.list {
        print_catalog();
        return ExitCode::SUCCESS;
    }

    let process = if args.self_process {
        match Process::current() {
            Some(process) => process,
            None => {
                eprintln!("error: cannot open the current process");
                return ExitCode::from(1);
            }
        }
    } else {
        match Process::attach(args.pid.unwrap()) {
            Ok(process) => process,
            Err(error) => {
                eprintln!("error: {error}");
                return ExitCode::from(1);
            }
        }
    };

    if args.cvars {
        return report_cvars(&process);
    }

    if args.schema {
        return report_schema(&process);
    }

    if args.scene {
        return report_scene(&process);
    }

    if args.all {
        return report_all(&process, args.json);
    }

    let Some(module) = process.find_module(&args.module) else {
        eprintln!(
            "error: module '{}' is not loaded in process {}",
            args.module,
            process.pid()
        );
        return ExitCode::from(2);
    };

    let buffers = match read_module(&process, &module) {
        Ok(buffers) => buffers,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };

    let segments: Vec<MemSegment<'_>> = buffers
        .iter()
        .map(|(segment, bytes)| MemSegment {
            start: segment.start,
            bytes,
        })
        .collect();

    // Known catalog modules have their own signature table. Unknown modules
    // keep the historical behaviour of scanning the client signatures, which
    // is what `--self --module libc.so.6` relies on as a smoke test.
    let specs: Vec<SpecEntry> = match ModuleId::from_name(&args.module) {
        Some(id) => catalog::entries_for(id)
            .iter()
            .map(|entry| entry.as_spec_entry())
            .collect(),
        None => ebolb::cs2::SPECS.to_vec(),
    };

    let diagnostics =
        Diagnostics::collect_with(module.name(), module.base(), &segments, &specs, |address| {
            read_pointer(&buffers, address)
        });

    if args.json {
        println!("{}", diagnostics.json());
    } else {
        println!("process {}", process.pid());
        println!("path    {}", module.path().display());
        print!("{}", diagnostics.table());

        let missing = diagnostics.missing();
        if !missing.is_empty() {
            println!("\nmissing: {}", missing.join(", "));
        }
        let duplicates = diagnostics.duplicates();
        if !duplicates.is_empty() {
            println!("ambiguous (multiple matches): {}", duplicates.join(", "));
        }
    }

    if diagnostics.is_complete() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    }
}

#[cfg(test)]
mod tests {
    use super::{find_bytes, VALUE_OFFSET};
    use ebolb::platform::Segment;

    #[test]
    fn finds_needles_and_ignores_partial_matches() {
        assert_eq!(find_bytes(b"xxabcxx", b"abc"), Some(2));
        assert_eq!(find_bytes(b"abcabc", b"abc"), Some(0));
        assert_eq!(find_bytes(b"abcab", b"abcabc"), None);
        assert_eq!(find_bytes(b"aaaa", b"ab"), None);
        assert_eq!(find_bytes(b"", b"a"), None);
    }

    #[test]
    fn reads_a_pointer_from_a_later_segment() {
        let first = Segment {
            start: 0x1000,
            end: 0x2000,
            writable: false,
            file_backed: true,
        };
        let second = Segment {
            start: 0x2000,
            end: 0x3000,
            writable: true,
            file_backed: false,
        };
        let mut second_bytes = vec![0u8; second.len()];
        second_bytes[0x18..0x20].copy_from_slice(&0xdead_beefu64.to_le_bytes());
        let buffers = vec![(first, vec![0u8; first.len()]), (second, second_bytes)];

        assert_eq!(super::read_pointer(&buffers, 0x2018), Some(0xdead_beef));
        assert_eq!(super::read_pointer(&buffers, 0x4018), None);
    }

    #[test]
    fn rtti_names_match_the_class_but_not_its_desc() {
        assert!(super::rtti_name_matches(
            "21CAggregateSceneObject",
            "CAggregateSceneObject"
        ));
        assert!(super::rtti_name_matches(
            "CAggregateSceneObject",
            "CAggregateSceneObject"
        ));
        assert!(!super::rtti_name_matches(
            "25CAggregateSceneObjectDesc",
            "CAggregateSceneObject"
        ));
        assert!(!super::rtti_name_matches(
            "21CAnimatableSceneObject",
            "CAggregateSceneObject"
        ));
    }

    #[test]
    fn finds_the_aggregate_vtable_and_skips_the_desc_vtable() {
        let base = 0x1000_0000usize;
        let ro = Segment {
            start: base,
            end: base + 0x100,
            writable: false,
            file_backed: true,
        };
        let data = Segment {
            start: base + 0x1000,
            end: base + 0x3000,
            writable: true,
            file_backed: true,
        };
        let aggregate_name = b"21CAggregateSceneObject\0";
        let desc_name = b"25CAggregateSceneObjectDesc\0";
        let aggregate_name_address = base + 0x20;
        let desc_name_address = base + 0x60;
        let mut ro_bytes = vec![0u8; ro.len()];
        ro_bytes[0x20..0x20 + aggregate_name.len()].copy_from_slice(aggregate_name);
        ro_bytes[0x60..0x60 + desc_name.len()].copy_from_slice(desc_name);

        let mut data_bytes = vec![0u8; data.len()];
        let put = |bytes: &mut Vec<u8>, at: usize, value: u64| {
            bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
        };
        let aggregate_typeinfo = (data.start + 0x100) as u64;
        let desc_typeinfo = (data.start + 0x140) as u64;
        put(&mut data_bytes, 0x108, aggregate_name_address as u64);
        put(&mut data_bytes, 0x148, desc_name_address as u64);
        let aggregate_vtable = data.start + 0x1010;
        let desc_vtable = data.start + 0x1110;
        put(&mut data_bytes, 0x1000, 0);
        put(&mut data_bytes, 0x1008, aggregate_typeinfo);
        put(&mut data_bytes, 0x1010, 0xdead);
        put(&mut data_bytes, 0x1100, 0);
        put(&mut data_bytes, 0x1108, desc_typeinfo);
        put(&mut data_bytes, 0x1110, 0xbeef);

        let buffers = vec![(ro, ro_bytes), (data, data_bytes)];
        assert_eq!(
            super::find_type_vtable(&buffers, "CAggregateSceneObject"),
            Some(aggregate_vtable)
        );
        assert_eq!(
            super::find_type_vtable(&buffers, "CAggregateSceneObjectDesc"),
            Some(desc_vtable)
        );
    }

    #[test]
    fn convar_layout_matches_the_known_source2_struct() {
        // name at 0x08, default value string at 0x10, float value at 0x24.
        assert_eq!(super::DEFAULT_VALUE_STRING, 0x08);
        assert_eq!(VALUE_OFFSET, 0x24 - 0x08);
    }
}
