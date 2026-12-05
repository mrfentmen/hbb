use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "hb", version, about = "Native Rust CLI for Hermes Agent")]
struct Cli {
    /// Profile name. Resolves to ~/.hermes/profiles/<name>.
    #[arg(short = 'p', long, global = true, env = "HERMES_PROFILE")]
    profile: Option<String>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Check paths, config, and gateway state.
    Doctor,
    /// Inspect Hermes configuration.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Print the config path for the selected profile.
    Path,
}

fn hermes_home(profile: Option<&str>) -> Result<PathBuf> {
    if let Some(name) = profile {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .context("HOME is not set")?;
        return Ok(PathBuf::from(home).join(".hermes/profiles").join(name));
    }

    if let Some(home) = std::env::var_os("HERMES_HOME") {
        return Ok(PathBuf::from(home));
    }

    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .context("HOME is not set")?;
    Ok(PathBuf::from(home).join(".hermes"))
}

fn doctor(profile: Option<&str>) -> Result<()> {
    let home = hermes_home(profile)?;
    let config = home.join("config.yaml");
    let gateway_pid = home.join("gateway.pid");
    let gateway_sock = home.join("gateway.sock");

    println!("Hermes home: {}", home.display());
    println!("Profile:     {}", profile.unwrap_or("default"));
    println!(
        "Config:      {}",
        if config.is_file() { "ok" } else { "missing" }
    );
    println!(
        "Gateway:     {}",
        if gateway_pid.is_file() || gateway_sock.exists() {
            "running or installed"
        } else {
            "not detected"
        }
    );
    println!("hb version:  {}", env!("CARGO_PKG_VERSION"));

    if !config.is_file() {
        anyhow::bail!("config.yaml not found at {}", config.display());
    }
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        None => {
            println!(
                "hb {} — chat is not implemented yet.",
                env!("CARGO_PKG_VERSION")
            );
            println!("Run `hb doctor` or `hb config path`. See PLAN.md.");
        }
        Some(Command::Doctor) => doctor(cli.profile.as_deref())?,
        Some(Command::Config {
            command: ConfigCommand::Path,
        }) => {
            let path = hermes_home(cli.profile.as_deref())?.join("config.yaml");
            println!("{}", path.display());
        }
    }
    Ok(())
}
