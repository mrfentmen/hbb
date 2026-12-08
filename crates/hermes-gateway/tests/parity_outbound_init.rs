//! Rust parity test for `gateway/outbound/__init__.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream is a docstring-only facade, and its test package
//! (`tests/gateway/outbound/__init__.py`) is empty. The only observable value
//! is `gateway.outbound.__doc__`, published as
//! `hermes_gateway::outbound::PACKAGE_DOC`.

// TIER: unit — the package docstring is preserved verbatim.
// PARITY: gateway/outbound/__init__.py @ a6d60ed
#[test]
fn outbound_package_doc_matches_upstream() {
    assert_eq!(
        hermes_gateway::outbound::PACKAGE_DOC,
        "Sending a message to a platform outside a running turn: ``hermes send`` and cron delivery.\n\n``send`` routes one message through the live gateway adapter or a standalone sender. ``senders`` holds the\nstandalone per-platform senders and the error and result helpers. ``targets`` parses and resolves\n``platform:chat_id[:thread]``.\n"
    );
}
