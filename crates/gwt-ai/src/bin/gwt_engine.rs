// SPDX-License-Identifier: GPL-3.0-only

//! Standalone `gwt-engine` binary (`GWI v1` threaded stdio interface, zero TUI/audio/net deps).

use std::env;
use std::process::ExitCode;

use gwt_ai::{ENGINE_NAME, ENGINE_VERSION, GWI_PROTOCOL_VERSION, run_gwi_threaded_stdio};

fn print_help() {
    println!("{ENGINE_NAME} {ENGINE_VERSION} ({GWI_PROTOCOL_VERSION})");
    println!("Standalone Witcher 3 Gwent TUI macro-strategy AI engine.");
    println!();
    println!("Usage:");
    println!("  {ENGINE_NAME}              Start interactive {GWI_PROTOCOL_VERSION} stdio loop");
    println!("  {ENGINE_NAME} -V|--version Print engine version");
    println!("  {ENGINE_NAME} -h|--help    Print this help message");
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = raw_args.iter().map(String::as_str).collect();

    match args.as_slice() {
        [] => {}
        ["-V" | "--version"] => {
            println!("{ENGINE_NAME} {ENGINE_VERSION} ({GWI_PROTOCOL_VERSION})");
            return ExitCode::SUCCESS;
        }
        ["-h" | "--help"] => {
            print_help();
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("{ENGINE_NAME}: invalid arguments (try `--help`)");
            return ExitCode::FAILURE;
        }
    }

    if let Err(err) = run_gwi_threaded_stdio() {
        eprintln!("{ENGINE_NAME}: stdio error: {err}");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}
