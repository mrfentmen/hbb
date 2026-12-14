//! Facade parity for `acp_adapter.__init__` (pin a6d60ed): the one-line
//! module docstring is the entire upstream contract; the upstream test
//! file (`tests/acp_adapter/__init__.py`) is empty.

use hermes_acp::ACP_ADAPTER_DESCRIPTION;

#[test]
fn facade_docstring_matches_upstream() {
    assert_eq!(
        ACP_ADAPTER_DESCRIPTION,
        "ACP (Agent Communication Protocol) adapter for hermes-agent."
    );
}
