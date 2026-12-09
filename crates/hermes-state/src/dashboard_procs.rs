//! Desktop backend argv classification for the orphan holder reaper.
//!
//! PARITY: `persistence/sqlite/_dashboard_procs.py` @ a6d60ed (whole
//! module). Wording follows `hermes_cli.dashboard_procs` as the reaper
//! runs it; consumed by the `_schema.py` orphan-holder path.

/// Index of the first `serve`/`dashboard` token in `argv`, if any.
///
/// PARITY: `_dashboard_subcommand_index` (upstream lines 5-6).
pub fn dashboard_subcommand_index(argv: &[String]) -> Option<usize> {
    argv.iter().position(|tok| tok == "serve" || tok == "dashboard")
}

/// True for Desktop-style `serve|dashboard --port 0` backends.
///
/// PARITY: `_is_ephemeral_port_zero_backend` (upstream lines 8-14).
/// `--port=0` compares after stripping surrounding whitespace of the
/// value (`tok.split("=", 1)[1].strip() == "0"` upstream).
pub fn is_ephemeral_port_zero_backend(argv: &[String]) -> bool {
    if dashboard_subcommand_index(argv).is_none() {
        return false;
    }
    argv.iter().enumerate().any(|(i, tok)| {
        (tok == "--port" && argv.get(i + 1).is_some_and(|next| next == "0"))
            || (tok.starts_with("--port=")
                && tok
                    .split_once('=')
                    .is_some_and(|(_, value)| value.trim() == "0"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn subcommand_index_finds_first_serve_or_dashboard() {
        assert_eq!(
            dashboard_subcommand_index(&argv(&["hermes", "serve", "--port", "0"])),
            Some(1)
        );
        assert_eq!(
            dashboard_subcommand_index(&argv(&["hermes", "dashboard"])),
            Some(1)
        );
        assert_eq!(dashboard_subcommand_index(&argv(&["hermes", "chat"])), None);
        assert_eq!(dashboard_subcommand_index(&argv(&[])), None);
    }

    #[test]
    fn ephemeral_port_zero_variants() {
        assert!(is_ephemeral_port_zero_backend(&argv(&[
            "hermes", "serve", "--port", "0"
        ])));
        assert!(is_ephemeral_port_zero_backend(&argv(&[
            "hermes", "dashboard", "--port=0"
        ])));
        assert!(is_ephemeral_port_zero_backend(&argv(&[
            "hermes", "serve", "--port= 0 "
        ])));
    }

    #[test]
    fn non_ephemeral_or_non_dashboard_backends() {
        assert!(!is_ephemeral_port_zero_backend(&argv(&[
            "hermes", "serve", "--port", "8642"
        ])));
        assert!(!is_ephemeral_port_zero_backend(&argv(&[
            "hermes", "serve", "--port"
        ])));
        assert!(!is_ephemeral_port_zero_backend(&argv(&[
            "hermes", "chat", "--port", "0"
        ])));
        assert!(!is_ephemeral_port_zero_backend(&argv(&[])));
    }
}
