//! Waits for a running CS2 process, attaches read-only, scans every signature
//! from [`ebolb::cs2::catalog`] and writes the resolved offsets to a dump file.
//!
//! The catalog covers every pattern the project resolves: `libclient.so`
//! (runtime offsets, input, physics world, Panorama client helpers),
//! `libscenesystem.so` (ImGui and the chams `DrawArray`), `libpanorama.so`
//! (native HUD panels) and `libschemasystem.so` (schema system). That means one
//! run reports everything a game update can break, instead of only the client
//! table.
//!
//! The main crate's `build.rs` reads the client lines and embeds the values, so
//! a `cargo build --release` uses the dumped offsets instead of resolving the
//! signatures at runtime. Non-client modules are written with their own kind so
//! the format stays unambiguous and `build.rs` skips them.
//!
//! ```text
//! ebolb-dumper                     # wait for cs2 forever, write dumper/offsets.txt
//! ebolb-dumper --timeout 300       # give up after 5 minutes
//! ebolb-dumper --pid 12345         # attach to a known pid
//! ebolb-dumper --output /tmp/o.txt
//! ```
//!
//! Attaching requires the same user as the game and ptrace permission
//! (`kernel.yama.ptrace_scope`).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ebolb::cs2::catalog::{self, ModuleId};
use ebolb::cs2::{Diagnostics, PatternReport, SpecEntry};
use ebolb::build::CLIENT_MODULE;
use ebolb::pattern::{MemSegment, Resolved};
use ebolb::platform::{Module, Process, Segment};

/// Default dump location: `dumper/offsets.txt`, which is also the path the
/// main crate's `build.rs` reads.
fn default_output() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("offsets.txt")
}

struct Args {
    pid: Option<u32>,
    output: PathBuf,
    timeout: Option<Duration>,
    interval: Duration,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            pid: None,
            output: default_output(),
            timeout: None,
            interval: Duration::from_millis(500),
        }
    }
}

fn usage() -> String {
    format!(
        "ebolb-dumper {} — dump CS2 offsets for the main crate\n\
         \n\
         Usage: ebolb-dumper [options]\n\
         \n\
         Without --pid the dumper waits for a process named 'cs2' to appear,\n\
         then for the modules in the signature catalog to be loaded.\n\
         \n\
         Options:\n\
         \x20 --pid <PID>       attach to a known process instead of waiting\n\
         \x20 --output <PATH>   dump file (default: {})\n\
         \x20 --timeout <SECS>  stop waiting after SECS (default: forever)\n\
         \x20 --interval <MS>   polling interval in milliseconds (default: 500)\n\
         \x20 -h, --help        show this help\n",
        env!("CARGO_PKG_VERSION"),
        default_output().display()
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
            "--output" => {
                args.output = iterator
                    .next()
                    .map(PathBuf::from)
                    .ok_or_else(|| "--output requires a value".to_owned())?;
            }
            "--timeout" => {
                let value = iterator
                    .next()
                    .ok_or_else(|| "--timeout requires a value".to_owned())?;
                let seconds = value
                    .parse::<u64>()
                    .map_err(|error| format!("invalid timeout '{value}': {error}"))?;
                args.timeout = (seconds > 0).then(|| Duration::from_secs(seconds));
            }
            "--interval" => {
                let value = iterator
                    .next()
                    .ok_or_else(|| "--interval requires a value".to_owned())?;
                let millis = value
                    .parse::<u64>()
                    .map_err(|error| format!("invalid interval '{value}': {error}"))?;
                args.interval = Duration::from_millis(millis.max(50));
            }
            "-h" | "--help" => return Ok(None),
            other => return Err(format!("unknown argument '{other}'")),
        }
    }

    Ok(Some(args))
}

fn process_exists(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).is_dir()
}

/// Finds a process whose `/proc/<pid>/comm` is `cs2`.
fn find_game_process() -> Option<u32> {
    let entries = std::fs::read_dir("/proc").ok()?;

    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        let Ok(comm) = std::fs::read_to_string(format!("/proc/{pid}/comm")) else {
            continue;
        };
        if comm.trim() == "cs2" {
            return Some(pid);
        }
    }

    None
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

/// Resolves `Op::Get` pointers from the copied module image.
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

struct ModuleDump {
    id: ModuleId,
    module: Module,
    diagnostics: Diagnostics,
}

struct Dump {
    pid: u32,
    modules: Vec<ModuleDump>,
    /// Field tables of the punch-related schema classes, read from the target.
    schema_punch: Vec<(String, Vec<(String, i32)>)>,
    /// Field tables of every lighting/scene class, read from the target.
    schema_lighting: Vec<(String, Vec<(String, i32)>)>,
}

/// One attach/scan attempt. `Ok(None)` means the process exists but the client
/// module is not ready yet (or its pages are still unreadable) — retry.
fn try_dump(pid: u32) -> Result<Option<Dump>, String> {
    let process = std::sync::Arc::new(Process::attach(pid)?);

    // The client module is the gate: everything else is optional and reported
    // as "not loaded" when the game has not mapped it yet.
    let Some(client) = process.find_module(CLIENT_MODULE) else {
        return Ok(None);
    };

    let mut modules = Vec::new();
    for id in ModuleId::ALL {
        let Some(module) = process.find_module(id.name()) else {
            if id == ModuleId::Client {
                return Ok(None);
            }
            eprintln!("note: {} is not loaded; skipping its signatures", id.name());
            continue;
        };

        let buffers = match read_module(&process, &module) {
            Ok(buffers) => buffers,
            Err(error) => {
                eprintln!("note: {error}; retrying");
                return Ok(None);
            }
        };

        let segments: Vec<MemSegment<'_>> = buffers
            .iter()
            .map(|(segment, bytes)| MemSegment {
                start: segment.start,
                bytes,
            })
            .collect();
        let specs: Vec<SpecEntry> = catalog::entries_for(id)
            .iter()
            .map(|entry| entry.as_spec_entry())
            .collect();

        let diagnostics =
            Diagnostics::collect_with(module.name(), module.base(), &segments, &specs, |address| {
                read_pointer(&buffers, address)
            });

        modules.push(ModuleDump {
            id,
            module,
            diagnostics,
        });
    }

    if !modules.iter().any(|dump| dump.id == ModuleId::Client) {
        let _ = client;
        return Ok(None);
    }

    // Walk the target's live schema for the recoil component layout. The
    // `schema_system` signature yields the SchemaSystem pointer the same way
    // the in-process resolver does.
    let schema_system = modules
        .iter()
        .find(|dump| dump.id == ModuleId::SchemaSystem)
        .and_then(|dump| {
            dump.diagnostics
                .reports
                .iter()
                .find(|report| report.name == "schema_system")
                .and_then(|report| report.resolved)
        })
        .and_then(|resolved| match resolved {
            Resolved::Address(address) => Some(address),
            Resolved::Offset(_) => None,
        });
    let schema_punch = match schema_system {
        Some(address) => {
            ebolb::cs2::schema::punch_classes_remote(std::sync::Arc::clone(&process), address)
        }
        None => Vec::new(),
    };
    let schema_lighting = match schema_system {
        Some(address) => {
            ebolb::cs2::schema::lighting_classes_remote(std::sync::Arc::clone(&process), address)
        }
        None => Vec::new(),
    };

    Ok(Some(Dump {
        pid,
        modules,
        schema_punch,
        schema_lighting,
    }))
}

fn status(report: &PatternReport) -> String {
    if let Some(error) = &report.error {
        error.clone()
    } else if report.matches > 1 {
        "ambiguous (multiple matches)".to_owned()
    } else if report.resolved.is_some() {
        "ok".to_owned()
    } else {
        "not found".to_owned()
    }
}

/// Kind names used for modules that `build.rs` must not embed as client
/// offsets. The client table keeps the historical `address`/`offset` names.
fn module_kind_prefix(id: ModuleId) -> Option<&'static str> {
    match id {
        ModuleId::Client => None,
        ModuleId::Scenesystem => Some("imgui"),
        ModuleId::Panorama => Some("panorama"),
        ModuleId::SchemaSystem => Some("schema"),
        ModuleId::Particles => Some("particles"),
    }
}

fn write_dump(path: &Path, dump: &Dump) -> std::io::Result<(usize, usize)> {
    let dumped_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);

    let mut output = String::new();
    let _ = writeln!(output, "# ebolb offsets dump");
    let _ = writeln!(
        output,
        "# generated by ebolb-dumper {}",
        env!("CARGO_PKG_VERSION")
    );
    let _ = writeln!(output, "# process: cs2 (pid {})", dump.pid);
    let _ = writeln!(output, "# modules: {}", dump.modules.len());
    let _ = writeln!(output, "# dumped_at_unix: {dumped_at}");
    let _ = writeln!(output, "#");
    let _ = writeln!(
        output,
        "# The main crate's build.rs embeds the client lines at compile time."
    );
    let _ = writeln!(output, "# Format: <name> <kind> <value>");
    let _ = writeln!(
        output,
        "#   kind 'address'         -> byte offset from libclient.so base (RVA)"
    );
    let _ = writeln!(
        output,
        "#   kind 'offset'          -> raw struct field offset in libclient.so"
    );
    let _ = writeln!(
        output,
        "#   kind 'imgui_address'   -> RVA from libscenesystem.so base"
    );
    let _ = writeln!(
        output,
        "#   kind 'panorama_*'      -> RVA/offset from libpanorama.so base"
    );
    let _ = writeln!(
        output,
        "#   kind 'schema_*'        -> RVA/offset from libschemasystem.so base"
    );
    let _ = writeln!(output, "#");

    let mut resolved = 0usize;
    let mut written = 0usize;

    for module_dump in &dump.modules {
        let base = module_dump.module.base();
        let prefix = module_kind_prefix(module_dump.id);

        let _ = writeln!(
            output,
            "# --- {} (base {base:#x}) ---",
            module_dump.module.name()
        );

        for report in &module_dump.diagnostics.reports {
            let Some(value) = report.resolved else {
                continue;
            };
            resolved += 1;

            let (kind, number) = match value {
                Resolved::Address(address) => {
                    if !module_dump.module.contains(address) {
                        let _ = writeln!(
                            output,
                            "# note {:<27} runtime pointer {address:#x} (not an image RVA; resolved live)",
                            report.name
                        );
                        continue;
                    }
                    let rva = address - base;
                    let kind = match prefix {
                        None => "address".to_owned(),
                        Some(prefix) => format!("{prefix}_address"),
                    };
                    (kind, rva)
                }
                Resolved::Offset(offset) => {
                    let kind = match prefix {
                        None => "offset".to_owned(),
                        Some(prefix) => format!("{prefix}_offset"),
                    };
                    (kind, offset.max(0) as usize)
                }
            };

            let _ = writeln!(output, "{:<28} {:<16} {number:#x}", report.name, kind);
            written += 1;
        }

        let _ = writeln!(output);
    }

    if !dump.schema_lighting.is_empty() {
        let _ = writeln!(output, "# Schema lighting/scene classes (live schema walk)");
        for (class, fields) in &dump.schema_lighting {
            let rendered = fields
                .iter()
                .map(|(field, offset)| format!("{field}@{offset:#x}"))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(output, "# {class}: {rendered}");
            eprintln!("schema {class}: {rendered}");
        }
        let _ = writeln!(output);
    }

    if !dump.schema_punch.is_empty() {
        let _ = writeln!(output, "# Schema punch classes (live schema walk)");
        for (class, fields) in &dump.schema_punch {
            let rendered = fields
                .iter()
                .map(|(field, offset)| format!("{field}@{offset:#x}"))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(output, "# {class}: {rendered}");
            eprintln!("schema {class}: {rendered}");
        }
        let _ = writeln!(output);
    }

    let _ = writeln!(output, "# Signature report (all modules)");
    for module_dump in &dump.modules {
        let _ = writeln!(
            output,
            "# [{}] {}/{} resolved",
            module_dump.module.name(),
            module_dump.diagnostics.resolved_count(),
            module_dump.diagnostics.reports.len()
        );
        for report in &module_dump.diagnostics.reports {
            let result = match report.resolved {
                Some(Resolved::Address(address)) => format!("{address:#x}"),
                Some(Resolved::Offset(offset)) => format!("+{offset:#x}"),
                None => "-".to_owned(),
            };
            let _ = writeln!(
                output,
                "# {:<28} {:>3} match(es)  {:<18} {}",
                report.name,
                report.matches,
                result,
                status(report)
            );
        }
    }

    let _ = writeln!(output);
    let _ = writeln!(output, "# Pattern bytes");
    for module_dump in &dump.modules {
        let _ = writeln!(output, "# [{}]", module_dump.module.name());
        for report in &module_dump.diagnostics.reports {
            let _ = writeln!(output, "# {:<28} {}", report.name, report.text);
        }
    }

    let _ = writeln!(output);
    let _ = writeln!(
        output,
        "# Schema/layout fallbacks (not read from the process; update by hand if the live schema moved)"
    );
    for offset in catalog::fallback_offsets() {
        let _ = writeln!(
            output,
            "# fallback {:<10} {:<44} {:#x}",
            offset.group, offset.name, offset.value
        );
    }

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, output)?;

    Ok((written, resolved))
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

    let started = Instant::now();
    let mut announced_waiting = false;

    loop {
        if let Some(timeout) = args.timeout {
            if started.elapsed() >= timeout {
                eprintln!("error: timed out waiting for cs2");
                return ExitCode::from(1);
            }
        }

        let pid = match args.pid {
            Some(pid) => {
                if !process_exists(pid) {
                    eprintln!("error: process {pid} does not exist");
                    return ExitCode::from(1);
                }
                pid
            }
            None => match find_game_process() {
                Some(pid) => pid,
                None => {
                    if !announced_waiting {
                        eprintln!("waiting for cs2 to start...");
                        announced_waiting = true;
                    }
                    sleep(args.interval);
                    continue;
                }
            },
        };

        match try_dump(pid) {
            Ok(Some(dump)) => {
                // At least one required lookup may still be missing while the
                // game is loading into a map; report it but write the dump so
                // partial runs are visible.
                match write_dump(&args.output, &dump) {
                    Ok((written, resolved)) => {
                        println!(
                            "dumped {written}/{resolved} offset(s) from {} (pid {}) -> {}",
                            dump.modules
                                .iter()
                                .map(|module| module.module.name())
                                .collect::<Vec<_>>()
                                .join(", "),
                            dump.pid,
                            args.output.display()
                        );
                        for module_dump in &dump.modules {
                            let missing = module_dump.diagnostics.missing();
                            if !missing.is_empty() {
                                eprintln!(
                                    "warning: {} unresolved patterns: {}",
                                    module_dump.module.name(),
                                    missing.join(", ")
                                );
                            }
                            for name in module_dump.diagnostics.duplicates() {
                                eprintln!(
                                    "warning: {} ambiguous pattern '{name}' matched more than once",
                                    module_dump.module.name()
                                );
                            }
                        }

                        for id in ModuleId::ALL {
                            if !dump.modules.iter().any(|module| module.id == id) {
                                eprintln!("note: {} not loaded; its signatures were skipped", id.name());
                            }
                        }

                        return ExitCode::SUCCESS;
                    }
                    Err(error) => {
                        eprintln!("error: cannot write {}: {error}", args.output.display());
                        return ExitCode::from(1);
                    }
                }
            }
            Ok(None) => {
                if args.pid.is_some() && !process_exists(pid) {
                    eprintln!("error: process {pid} exited before {CLIENT_MODULE} was ready");
                    return ExitCode::from(1);
                }
                if !announced_waiting {
                    eprintln!("waiting for {CLIENT_MODULE} in process {pid}...");
                    announced_waiting = true;
                }
                sleep(args.interval);
            }
            Err(error) => {
                eprintln!("error: {error}");
                return ExitCode::from(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::read_pointer;
    use ebolb::platform::Segment;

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

        assert_eq!(read_pointer(&buffers, 0x2018), Some(0xdead_beef));
        assert_eq!(read_pointer(&buffers, 0x4018), None);
    }
}
