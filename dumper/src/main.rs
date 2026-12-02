//! Waits for a running CS2 process, attaches read-only, scans every signature
//! from [`vibekill::cs2::SPECS`] against `libclient.so` and writes the resolved
//! offsets to a dump file. It also scans [`vibekill::cs2::imgui::SPECS`] against
//! `libscenesystem.so` and dumps the ImGui addresses the in-game menu calls
//! (kind `imgui_address`).
//!
//! The main crate's `build.rs` reads that file and embeds the values, so a
//! `cargo build --release` uses the dumped offsets instead of resolving the
//! signatures at runtime.
//!
//! ```text
//! vibekill-dumper                     # wait for cs2 forever, write dumper/offsets.txt
//! vibekill-dumper --timeout 300       # give up after 5 minutes
//! vibekill-dumper --pid 12345         # attach to a known pid
//! vibekill-dumper --output /tmp/o.txt
//! ```
//!
//! Attaching requires the same user as the game and ptrace permission
//! (`kernel.yama.ptrace_scope`).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use vibekill::build::CLIENT_MODULE;
use vibekill::cs2::{imgui, Diagnostics, PatternReport};
use vibekill::pattern::{MemSegment, Resolved};
use vibekill::platform::{Module, Process, Segment};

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
    let imgui_module = imgui::MODULE;
    format!(
        "vibekill-dumper {} — dump CS2 offsets for the main crate\n\
         \n\
         Usage: vibekill-dumper [options]\n\
         \n\
         Without --pid the dumper waits for a process named 'cs2' to appear,\n\
         then for '{CLIENT_MODULE}' (and '{imgui_module}' for the ImGui\n\
         addresses) to be loaded.\n\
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

/// Resolves `Op::Get` pointers from the copied module image. None of the
/// current signatures use it; `None` surfaces it as an error instead of
/// silently reading the wrong address.
fn read_pointer(buffers: &[(Segment, Vec<u8>)], address: usize) -> Option<usize> {
    for (segment, bytes) in buffers {
        let Some(offset) = address.checked_sub(segment.start) else {
            continue;
        };
        let end = offset.checked_add(std::mem::size_of::<usize>())?;
        let value = bytes.get(offset..end)?;
        return Some(usize::from_le_bytes(value.try_into().ok()?));
    }
    None
}

/// ImGui addresses resolved from `libscenesystem.so`.
struct ImguiDump {
    module: Module,
    diagnostics: Diagnostics,
}

struct Dump {
    pid: u32,
    module: Module,
    diagnostics: Diagnostics,
    imgui: Option<ImguiDump>,
}

/// One attach/scan attempt. `Ok(None)` means the process exists but the client
/// module is not ready yet (or its pages are still unreadable) — retry.
fn try_dump(pid: u32) -> Result<Option<Dump>, String> {
    let process = Process::attach(pid)?;

    let Some(module) = process.find_module(CLIENT_MODULE) else {
        return Ok(None);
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

    let diagnostics = Diagnostics::collect(module.name(), module.base(), &segments, |address| {
        read_pointer(&buffers, address)
    });
    let imgui = scan_imgui(&process);

    Ok(Some(Dump {
        pid,
        module,
        diagnostics,
        imgui,
    }))
}

/// Scans the Dear ImGui copy inside `libscenesystem.so`, when it is loaded.
///
/// Failure is not fatal: the main crate keeps constants for every ImGui
/// address and only prefers the dumped values.
fn scan_imgui(process: &Process) -> Option<ImguiDump> {
    let module = process.find_module(imgui::MODULE)?;
    let buffers = match read_module(process, &module) {
        Ok(buffers) => buffers,
        Err(error) => {
            eprintln!("note: {error}; skipping the ImGui addresses");
            return None;
        }
    };

    let segments: Vec<MemSegment<'_>> = buffers
        .iter()
        .map(|(segment, bytes)| MemSegment {
            start: segment.start,
            bytes,
        })
        .collect();

    let diagnostics = Diagnostics::collect_with(
        module.name(),
        module.base(),
        &segments,
        imgui::SPECS,
        |address| read_pointer(&buffers, address),
    );

    Some(ImguiDump { module, diagnostics })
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

fn write_dump(path: &Path, dump: &Dump) -> std::io::Result<(usize, usize)> {
    let base = dump.module.base();
    let dumped_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);

    let mut output = String::new();
    let _ = writeln!(output, "# VibeKill offsets dump");
    let _ = writeln!(
        output,
        "# generated by vibekill-dumper {}",
        env!("CARGO_PKG_VERSION")
    );
    let _ = writeln!(output, "# process: cs2 (pid {})", dump.pid);
    let _ = writeln!(output, "# module: {}", dump.module.name());
    let _ = writeln!(output, "# module_base: {base:#x}");
    let _ = writeln!(output, "# dumped_at_unix: {dumped_at}");
    let _ = writeln!(output, "#");
    let _ = writeln!(
        output,
        "# The main crate's build.rs embeds this file at compile time."
    );
    let _ = writeln!(output, "# Format: <name> <kind> <value>");
    let _ = writeln!(
        output,
        "#   kind 'address' -> byte offset from the module base (RVA)"
    );
    let _ = writeln!(
        output,
        "#   kind 'offset'  -> raw struct field offset"
    );
    let _ = writeln!(output, "#");

    let mut resolved = 0usize;
    let mut written = 0usize;

    for report in &dump.diagnostics.reports {
        let Some(value) = report.resolved else {
            continue;
        };
        resolved += 1;

        let (kind, number) = match value {
            Resolved::Address(address) => {
                let Some(rva) = address.checked_sub(base) else {
                    let _ = writeln!(
                        output,
                        "# skipped {:<24} address {address:#x} is below the module base",
                        report.name
                    );
                    continue;
                };
                ("address", rva)
            }
            Resolved::Offset(offset) => ("offset", offset.max(0) as usize),
        };

        let _ = writeln!(output, "{:<24} {:<8} {number:#x}", report.name, kind);
        written += 1;
    }

    if let Some(imgui) = &dump.imgui {
        let imgui_base = imgui.module.base();
        let _ = writeln!(output);
        let _ = writeln!(
            output,
            "# ImGui addresses in {} (RVA from that module's base)",
            imgui.module.name()
        );
        for report in &imgui.diagnostics.reports {
            let Some(Resolved::Address(address)) = report.resolved else {
                continue;
            };
            let Some(rva) = address.checked_sub(imgui_base) else {
                continue;
            };
            let _ = writeln!(
                output,
                "{:<24} {:<13} {rva:#x}",
                report.name, "imgui_address"
            );
            resolved += 1;
            written += 1;
        }
    }

    let _ = writeln!(output);
    let _ = writeln!(output, "# Signature report");
    for report in &dump.diagnostics.reports {
        let result = match report.resolved {
            Some(Resolved::Address(address)) => format!("{address:#x}"),
            Some(Resolved::Offset(offset)) => format!("+{offset:#x}"),
            None => "-".to_owned(),
        };
        let _ = writeln!(
            output,
            "# {:<24} {:>3} match(es)  {:<18} {}",
            report.name,
            report.matches,
            result,
            status(report)
        );
    }

    let _ = writeln!(output);
    let _ = writeln!(output, "# Pattern bytes");
    for report in &dump.diagnostics.reports {
        let _ = writeln!(output, "# {:<24} {}", report.name, report.text);
    }

    if let Some(imgui) = &dump.imgui {
        let _ = writeln!(output);
        let _ = writeln!(
            output,
            "# ImGui signature report ({})",
            imgui.module.name()
        );
        for report in &imgui.diagnostics.reports {
            let result = match report.resolved {
                Some(Resolved::Address(address)) => format!("{address:#x}"),
                Some(Resolved::Offset(offset)) => format!("+{offset:#x}"),
                None => "-".to_owned(),
            };
            let _ = writeln!(
                output,
                "# {:<24} {:>3} match(es)  {:<18} {}",
                report.name,
                report.matches,
                result,
                status(report)
            );
        }
        let _ = writeln!(output);
        let _ = writeln!(output, "# ImGui pattern bytes");
        for report in &imgui.diagnostics.reports {
            let _ = writeln!(output, "# {:<24} {}", report.name, report.text);
        }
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
                // partial runs are visible. The build only uses complete dumps.
                let missing = dump.diagnostics.missing();
                match write_dump(&args.output, &dump) {
                    Ok((written, resolved)) => {
                        println!(
                            "dumped {written}/{resolved} offset(s) from {} (pid {}) -> {}",
                            dump.module.name(),
                            dump.pid,
                            args.output.display()
                        );
                        if !missing.is_empty() {
                            eprintln!("warning: unresolved patterns: {}", missing.join(", "));
                        }
                        for name in dump.diagnostics.duplicates() {
                            eprintln!("warning: ambiguous pattern '{name}' matched more than once");
                        }
                        match &dump.imgui {
                            Some(imgui) => {
                                let missing = imgui.diagnostics.missing();
                                if !missing.is_empty() {
                                    eprintln!(
                                        "warning: unresolved ImGui patterns: {}",
                                        missing.join(", ")
                                    );
                                }
                                for name in imgui.diagnostics.duplicates() {
                                    eprintln!(
                                        "warning: ambiguous ImGui pattern '{name}' matched more than once"
                                    );
                                }
                            }
                            None => eprintln!(
                                "note: {} not loaded; ImGui addresses skipped",
                                imgui::MODULE
                            ),
                        }
                        return ExitCode::SUCCESS;
                    }
                    Err(error) => {
                        eprintln!(
                            "error: cannot write {}: {error}",
                            args.output.display()
                        );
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
