//! `hbb doctor`: read-only diagnostics (SPEC §19 test 2).
//!
//! Every check here is a filesystem metadata probe (`is_dir` / `is_file`)
//! or a single small read of the `active_profile` selector by the resolver.
//! Doctor never writes, never opens `state.db`, and never reads the contents
//! of `auth.json` or `.env` — it reports presence only, so no secret can
//! leak into its output.
//!
//! Exit code is 0 when the required checks pass (home directory exists and
//! `config.yaml` is present); otherwise 1 with the failed checks named on
//! stderr. Optional items (state DB, auth, gateway) are reported but do not
//! fail the run.

use crate::config_cmd::{resolve_home, selected_profile_name};
use crate::exit::HbbError;

/// Run the read-only checks and report them on stdout.
pub fn doctor(profile: Option<&str>) -> Result<(), HbbError> {
    let home = resolve_home(profile)?;
    let name = selected_profile_name(profile)?;
    let config = home.join("config.yaml");
    let state_db = home.join("state.db");
    let auth = home.join("auth.json");
    let env_file = home.join(".env");
    let gateway_pid = home.join("gateway.pid");
    let gateway_sock = home.join("gateway.sock");

    let mut failures: Vec<String> = Vec::new();

    println!("Hermes home: {}", home.display());
    println!("Profile:     {name}");
    println!(
        "Home dir:    {}",
        status(home.is_dir(), &mut failures, "Hermes home directory")
    );
    println!(
        "Config:      {}",
        status(
            config.is_file(),
            &mut failures,
            &format!("config.yaml not found at {}", config.display())
        )
    );
    println!(
        "State DB:    {}",
        if state_db.is_file() { "ok" } else { "missing" }
    );
    println!(
        "Auth:        {}",
        if auth.is_file() { "present" } else { "missing" }
    );
    println!(
        ".env:        {}",
        if env_file.is_file() {
            "present"
        } else {
            "missing"
        }
    );
    println!(
        "Gateway:     {}",
        if gateway_pid.is_file() || gateway_sock.exists() {
            "running or installed"
        } else {
            "not detected"
        }
    );
    println!("hbb version: {}", env!("CARGO_PKG_VERSION"));

    if failures.is_empty() {
        Ok(())
    } else {
        Err(HbbError::Failed(format!(
            "doctor: {} check(s) failed: {}",
            failures.len(),
            failures.join("; ")
        )))
    }
}

/// Report a required check: `"ok"` when it passes, `"missing"` plus a
/// recorded failure when it does not.
fn status(passed: bool, failures: &mut Vec<String>, failure: &str) -> &'static str {
    if passed {
        "ok"
    } else {
        failures.push(failure.to_string());
        "missing"
    }
}
