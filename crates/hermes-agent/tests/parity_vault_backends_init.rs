//! Rust parity tests for `agent/vault_backends/__init__.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream `tests/agent/test_vault_backends.py` exercises
//! the `unlock` and `bitwarden` submodules, not this facade. The observable
//! surface of the root is `__doc__`, `__name__` and `__all__`.

use hermes_agent::vault_backends::{is_exported, ALL, PACKAGE, PACKAGE_DOC};

// TIER: unit — package docstring preserved verbatim.
// PARITY: agent/vault_backends/__init__.py @ a6d60ed (module docstring)
#[test]
fn vault_backends_package_doc_matches_upstream() {
    assert_eq!(
        PACKAGE_DOC,
        r#"Login backends for the browser credential vault.

The local Fernet store (``agent/vault_store.py``) is one backend; 1Password
(``op``) and Bitwarden Password Manager (``bw``) are the others. Every backend
hands the agent the same shape — opaque handle + login metadata — and resolves
the password server-side at fill time only. Handles are namespaced by backend
(``vault_…`` local, ``op:…``, ``bw:…``) so the browser tools need no schema
change to route to the right one.

External managers are locked until the user unlocks them for the current
session (``agent/vault_backends/unlock.py``); the master password is typed
into a masked prompt owned by the surface (CLI panel, Desktop dialog) and is
never a tool argument, never argv, never persisted.
"#
    );
}

// TIER: unit — module name and ordered `__all__` preserved.
// PARITY: agent/vault_backends/__init__.py @ a6d60ed (`__all__`)
#[test]
fn vault_backends_exports_match_upstream_all() {
    assert_eq!(PACKAGE, "agent.vault_backends");
    assert_eq!(
        ALL,
        [
            "LoginBackend",
            "UnlockRequired",
            "backend_for_handle",
            "enabled_backends",
        ]
    );
}

// TIER: unit — membership check covers the exports and rejects undeclared names.
// PARITY: agent/vault_backends/__init__.py @ a6d60ed (`__all__` membership)
#[test]
fn vault_backends_export_lookup_is_exact_and_closed() {
    for name in ALL {
        assert!(is_exported(name), "{name}");
    }
    for name in [
        "",
        "base",
        "unlock",
        "local",
        "op",
        "LoginBackends",
        "LoginBackend ",
    ] {
        assert!(!is_exported(name), "{name}");
    }
}
