//! clap root and command tree (SPEC §14.2, M1 surface only).
//!
//! Only commands implemented in Rust appear here. Anything else is an
//! explicit "not implemented" error in M1, never a fake success and never a
//! silent passthrough to Python, so unlisted commands are rejected by clap
//! as usage errors (exit code 2) instead of being advertised.
//!
//! `--version` is handled by clap during parsing, before any command runs,
//! so it never opens config or state (R0 task 4).

use clap::{Parser, Subcommand};

/// Native Rust CLI for Hermes Agent.
#[derive(Parser)]
#[command(name = "hbb", version, about = "Native Rust CLI for Hermes Agent")]
pub struct Cli {
    /// Profile name. Resolves to <root>/profiles/<name>.
    #[arg(short = 'p', long, global = true, env = "HERMES_PROFILE")]
    pub profile: Option<String>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand)]
pub enum Command {
    /// Check paths, config, and gateway state (read-only).
    Doctor,
    /// Inspect Hermes configuration.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Inspect sessions from the state store (read-only copy).
    Sessions {
        #[command(subcommand)]
        command: SessionsCommand,
    },
}

#[derive(Subcommand)]
pub enum SessionsCommand {
    /// List sessions: id, title, model, updated time, message count.
    List,
    /// Show one session's stable columns.
    Show {
        /// Session id, or a unique id prefix.
        id: String,
    },
}

#[derive(Subcommand)]
pub enum ConfigCommand {
    /// Print the config path for the selected profile.
    Path,
    /// Print the config with secrets masked (YAML, or JSON with --json).
    Show {
        /// Mask secret values (the default; accepted for explicitness).
        #[arg(long)]
        masked: bool,
        /// Print masked JSON instead of masked YAML.
        #[arg(long)]
        json: bool,
    },
}
