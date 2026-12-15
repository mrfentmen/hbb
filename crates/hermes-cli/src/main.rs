//! `hbb` binary entry point: parse, dispatch, map errors to exit codes.
//!
//! Thin by design (FILEMAP): argument parsing lives in `cli`, routing in
//! `dispatch`, behavior in the command modules, and exit codes in `exit`.
//! Errors print one actionable line on stderr (`hbb: <message>`) and exit
//! with the code from SPEC §14.3. Nothing here opens config or state.

mod cli;
mod config_cmd;
mod dispatch;
mod doctor;
mod exit;
mod sessions_cmd;

use std::process::ExitCode;

use clap::Parser;

fn main() -> ExitCode {
    let parsed = cli::Cli::parse();
    match dispatch::dispatch(parsed) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("hbb: {err}");
            err.exit_code()
        }
    }
}
