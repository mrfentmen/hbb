//! Desktop backend argv test used by the orphan holder reaper.
//!
//! PARITY: `persistence/sqlite/_dashboard_procs.py` @ a6d60ed (whole module).
//!
//! Mirrors what `hermes_cli.dashboard_procs` runs: locate a `serve`/`dashboard`
//! subcommand token, then accept a Desktop-style `--port 0` (or `--port=0`)
//! backend.

/// PARITY: `_dashboard_subcommand_index(argv) -> int | None`.
///
/// Index of the first `serve`/`dashboard` token, or `None` when absent.
pub fn dashboard_subcommand_index(argv: &[String]) -> Option<usize> {
    argv.iter()
        .position(|tok| tok == "serve" || tok == "dashboard")
}

/// PARITY: `_is_ephemeral_port_zero_backend(argv) -> bool`.
///
/// True only when a `serve`/`dashboard` subcommand exists and some `--port`
/// pair or `--port=` assignment carries exactly `0` after trimming.
pub fn is_ephemeral_port_zero_backend(argv: &[String]) -> bool {
    if dashboard_subcommand_index(argv).is_none() {
        return false;
    }
    argv.iter().enumerate().any(|(i, tok)| {
        (tok == "--port" && i + 1 < argv.len() && argv[i + 1] == "0")
            || (tok.starts_with("--port=")
                && tok.split_once('=').map(|(_, value)| value.trim()) == Some("0"))
    })
}
