//! Route the parsed CLI to its command implementation.

use clap::CommandFactory;

use crate::cli::{Cli, Command, ConfigCommand, SessionsCommand};
use crate::config_cmd;
use crate::doctor;
use crate::exit::HbbError;
use crate::sessions_cmd;

/// Run the selected command. `--help` and `--version` never reach here:
/// clap handles them during parsing.
pub fn dispatch(cli: Cli) -> Result<(), HbbError> {
    match cli.command {
        // R1 task 11: no arguments prints the help text and exits. There
        // is no REPL yet (chat lands in R2), so nothing here may read
        // stdin or block — task 12.
        None => Cli::command()
            .print_help()
            .map_err(|err| HbbError::Failed(format!("cannot print help: {err}"))),
        Some(Command::Doctor) => doctor::doctor(cli.profile.as_deref()),
        Some(Command::Config {
            command: ConfigCommand::Path,
        }) => config_cmd::cmd_path(cli.profile.as_deref()),
        Some(Command::Config {
            command: ConfigCommand::Show { json, .. },
        }) => config_cmd::cmd_show(cli.profile.as_deref(), json),
        Some(Command::Sessions {
            command: SessionsCommand::List,
        }) => sessions_cmd::cmd_list(cli.profile.as_deref()),
        Some(Command::Sessions {
            command: SessionsCommand::Show { id },
        }) => sessions_cmd::cmd_show(cli.profile.as_deref(), &id),
    }
}
