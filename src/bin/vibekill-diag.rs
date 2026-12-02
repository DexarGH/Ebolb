//! Prints a signature report for a running CS2 process.
//!
//! The tool attaches read-only to the game, scans the client module for every
//! signature in [`vibekill::cs2::SPECS`], counts occurrences and resolves the
//! result exactly like the injected runtime does. Use it after a game update
//! to see which patterns broke or became ambiguous.
//!
//! ```text
//! vibekill-diag --pid 12345
//! vibekill-diag --pid 12345 --module libclient.so --json
//! vibekill-diag --self --module libc.so.6
//! ```
//!
//! Exit codes: `0` all signatures resolved, `2` at least one missing,
//! `1` usage or I/O error.

use std::process::ExitCode;

use vibekill::cs2::Diagnostics;
use vibekill::pattern::MemSegment;
use vibekill::platform::{Module, Process, Segment};

struct Args {
    pid: Option<u32>,
    self_process: bool,
    module: String,
    json: bool,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            pid: None,
            self_process: false,
            module: vibekill::build::CLIENT_MODULE.to_owned(),
            json: false,
        }
    }
}

fn usage() -> String {
    format!(
        "vibekill-diag — signature report for a running game process\n\
         \n\
         Usage: vibekill-diag --pid <PID> [--module <NAME>] [--json]\n\
         \x20      vibekill-diag --self [--module <NAME>] [--json]\n\
         \n\
         Options:\n\
         \x20 --pid <PID>      process id to inspect (read-only)\n\
         \x20 --self          inspect this process (smoke test / debugging)\n\
         \x20 --module <NAME> module file name (default: {})\n\
         \x20 --json          machine-readable output\n\
         \x20 -h, --help      show this help\n\
         \n\
         Exit codes: 0 all signatures resolved, 2 missing signatures, 1 error.",
        vibekill::build::CLIENT_MODULE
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
            "-h" | "--help" => return Ok(None),
            other => return Err(format!("unknown argument '{other}'")),
        }
    }

    if args.pid.is_none() && !args.self_process {
        return Err("specify --pid <PID> or --self".to_owned());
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

/// Resolves `Op::Get` pointers from the module image itself. None of the
/// current signatures needs this; returning `None` surfaces it as an error
/// instead of silently reading the wrong address.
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

    let diagnostics = Diagnostics::collect(module.name(), module.base(), &segments, |address| {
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
