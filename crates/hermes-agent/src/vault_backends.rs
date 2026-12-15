//! Login-backend package facade for the browser credential vault.
//!
//! PARITY: `agent/vault_backends/__init__.py` @ a6d60ed (whole module, 18
//! LOC). Upstream is a docstring, one import of four names from
//! `agent.vault_backends.base`, and an `__all__` list. The four names belong
//! to the separate `base` ledger row; no stand-in types or functions are
//! defined here. The portable observable surface is the package docstring,
//! the module name and the ordered public-name list.

/// `agent.vault_backends.__doc__` @ a6d60ed, verbatim.
pub const PACKAGE_DOC: &str = r#"Login backends for the browser credential vault.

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
"#;

/// Upstream module `__name__`.
pub const PACKAGE: &str = "agent.vault_backends";

/// Upstream `__all__`, in declaration order.
pub const ALL: [&str; 4] = [
    "LoginBackend",
    "UnlockRequired",
    "backend_for_handle",
    "enabled_backends",
];

/// Whether `name` is in the package's public surface (`__all__`).
pub fn is_exported(name: &str) -> bool {
    ALL.contains(&name)
}
