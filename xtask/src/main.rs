//! Code generation and table maintenance tasks.
//!
//! `cargo xtask <command>` regenerates the static schema model and effective-dated
//! tables from the vendored XSDs. Output is committed, never generated at build
//! time, so builds stay deterministic and offline.
//!
//! Available commands (E3.1):
//!
//! * `fetch-xsd` — download the official XSDs and verify them against
//!   `crates/fattura-core/data/xsd/MANIFEST.tsv`;
//! * `fetch-xsd --write` — same, then update changed files, the manifest and
//!   the `SOURCES.md` table. An unchanged re-fetch produces no diff;
//! * `check-xsd` — offline verification used by CI: vendored files, manifest
//!   and provenance table must agree.

mod fetch_xsd;

use std::process::ExitCode;

const USAGE: &str = "\
usage: cargo xtask <command>

commands:
  fetch-xsd [--write]  download official XSDs and verify against the manifest
  check-xsd            offline check that vendored XSDs match the manifest
  help                 print this message
";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    let result = match command.as_deref() {
        None | Some("help" | "--help" | "-h") => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some("fetch-xsd") => run_fetch(args),
        Some("check-xsd") => match args.next() {
            None => fetch_xsd::check_xsd(),
            Some(other) => Err(format!("check-xsd takes no arguments (got {other:?})")),
        },
        Some(other) => Err(format!("unknown command {other:?}\n{USAGE}")),
    };

    match result {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("xtask: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Parses `fetch-xsd [--write]` and runs it.
fn run_fetch(args: impl Iterator<Item = String>) -> Result<String, String> {
    let mut write = false;
    for arg in args {
        if arg == "--write" {
            write = true;
        } else {
            return Err(format!("unknown argument for fetch-xsd: {arg:?}"));
        }
    }
    fetch_xsd::fetch_xsd(write)
}
