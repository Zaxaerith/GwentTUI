// SPDX-License-Identifier: GPL-3.0-only

//! Standalone `gwt-engine` binary (`GWI v1` threaded stdio interface + `--arena` self-play CLI,
//! zero TUI/audio/net deps).

use std::env;
use std::process::ExitCode;

use gwt_ai::arena::{EngineCliCommand, execute_arena_cli, parse_engine_cli_args};
use gwt_ai::{ENGINE_NAME, ENGINE_VERSION, GWI_PROTOCOL_VERSION, run_gwi_threaded_stdio};

fn print_help() {
    println!("{ENGINE_NAME} {ENGINE_VERSION} ({GWI_PROTOCOL_VERSION})");
    println!("Standalone Witcher 3 Gwent TUI macro-strategy AI engine.");
    println!();
    println!("Usage:");
    println!("  {ENGINE_NAME}              Start interactive {GWI_PROTOCOL_VERSION} stdio loop");
    println!("  {ENGINE_NAME} --arena [OPTIONS]");
    println!("                             Run deterministic self-play benchmark arena");
    println!("  {ENGINE_NAME} -V|--version Print engine version");
    println!("  {ENGINE_NAME} -h|--help    Print this help message");
    println!();
    println!("Arena Options:");
    println!("  --games <N>                Number of self-play games (default: 4)");
    println!("  --p1 <NR|NG|ST|MO|SK>      Player 1 faction (default: NR)");
    println!("  --p2 <NR|NG|ST|MO|SK>      Player 2 faction (default: NG)");
    println!("  --diff-p1 <Novice|Adept|Veteran|Master>");
    println!("                             Player 1 AI difficulty (default: Adept)");
    println!("  --diff-p2 <Novice|Adept|Veteran|Master>");
    println!("                             Player 2 AI difficulty (default: Adept)");
    println!("  --seed <N>                 Base PRNG seed (default: 42)");
    println!("  --json                     Output machine-readable ArenaReport JSON");
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = raw_args.iter().map(String::as_str).collect();

    match parse_engine_cli_args(&args) {
        Ok(EngineCliCommand::GwiStdio) => {
            if let Err(err) = run_gwi_threaded_stdio() {
                eprintln!("{ENGINE_NAME}: stdio error: {err}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Ok(EngineCliCommand::Version) => {
            println!("{ENGINE_NAME} {ENGINE_VERSION} ({GWI_PROTOCOL_VERSION})");
            ExitCode::SUCCESS
        }
        Ok(EngineCliCommand::Help) => {
            print_help();
            ExitCode::SUCCESS
        }
        Ok(EngineCliCommand::Arena(config)) => match execute_arena_cli(&config) {
            Ok(output) => {
                println!("{output}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("{ENGINE_NAME}: arena error: {err}");
                ExitCode::FAILURE
            }
        },
        Err(err) => {
            eprintln!("{ENGINE_NAME}: {err} (try `--help`)");
            ExitCode::FAILURE
        }
    }
}
