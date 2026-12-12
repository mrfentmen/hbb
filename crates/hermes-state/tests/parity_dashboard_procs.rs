//! Parity oracles for `persistence.sqlite._dashboard_procs`
//! (`persistence/sqlite/_dashboard_procs.py` @ a6d60ed, whole module).

use hermes_state::dashboard_procs::{
    dashboard_subcommand_index, is_ephemeral_port_zero_backend,
};

fn argv(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn subcommand_index_finds_first_serve_or_dashboard() {
    assert_eq!(dashboard_subcommand_index(&argv(&["hermes"])), None);
    assert_eq!(
        dashboard_subcommand_index(&argv(&["hermes", "serve", "--port", "0"])),
        Some(1)
    );
    assert_eq!(
        dashboard_subcommand_index(&argv(&["hermes", "dashboard"])),
        Some(1)
    );
    // Upstream returns the first matching token, even if both appear.
    assert_eq!(
        dashboard_subcommand_index(&argv(&["serve", "dashboard"])),
        Some(0)
    );
}

#[test]
fn port_zero_backends_need_a_dashboard_subcommand() {
    assert!(is_ephemeral_port_zero_backend(&argv(&[
        "hermes", "serve", "--port", "0"
    ])));
    assert!(is_ephemeral_port_zero_backend(&argv(&[
        "hermes",
        "dashboard",
        "--port=0"
    ])));
    // `--port=` value is stripped before comparison.
    assert!(is_ephemeral_port_zero_backend(&argv(&[
        "hermes",
        "dashboard",
        "--port= 0 "
    ])));
    // Port 0 without serve/dashboard is not the Desktop backend shape.
    assert!(!is_ephemeral_port_zero_backend(&argv(&[
        "hermes", "--port", "0"
    ])));
}

#[test]
fn non_zero_and_malformed_port_forms_are_rejected() {
    assert!(!is_ephemeral_port_zero_backend(&argv(&[
        "serve", "--port", "1"
    ])));
    assert!(!is_ephemeral_port_zero_backend(&argv(&[
        "serve", "--port"
    ])));
    assert!(!is_ephemeral_port_zero_backend(&argv(&[
        "serve", "--port=0=1"
    ])));
    assert!(!is_ephemeral_port_zero_backend(&argv(&[
        "serve", "--port=00"
    ])));
    assert!(!is_ephemeral_port_zero_backend(&argv(&["serve"])));
}
