//! Route the parsed CLI to its command implementation.

use crate::cli::{Cli, Command, ConfigCommand, SessionsCommand};
use crate::config_cmd;
use crate::doctor;
use crate::exit::HbbError;
use crate::sessions_cmd;

/// Run the selected command. `--help` and `--version` never reach here:
/// clap handles them during parsing.
pub fn dispatch(cli: Cli) -> Result<(), HbbError> {
    match cli.command {
        // R1 task 11 replaces this with help output; until `chat` exists,
        // no-argument mode must say so and exit instead of hanging.
        None => {
            println!(
                "hbb {} — chat is not implemented yet.",
                env!("CARGO_PKG_VERSION")
            );
            println!("Run `hbb doctor` or `hbb config path`. See PLAN.md.");
            Ok(())
        }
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
