//! Worker half of `gateway.run._async_profile_runtime_scope` (#144883).
//!
//! PARITY: `gateway/run_profile_scope.py` @ a6d60ed (whole module, 25 lines).
//!
//! The caller supplies both file-reading seams: `load_secrets` hydrates and
//! loads the routed profile's secrets, and `enter_scope` binds that profile's
//! home and secrets while the terminal policy is read. This module owns only
//! their ordering, so a stalled read can be moved off the gateway loop by the
//! caller (this leaf crate has no async runtime) and the loop then binds the
//! prepared values without reading either file again.
//!
//! Divergence: upstream passes a context manager and reads an ambient
//! `get_terminal_scope()`; here `enter_scope` returns the policy snapshot read
//! under its binding, so the caller's guard drops before the values are
//! returned. The refusal scope is a policy value, never an error from this
//! function — an unreadable policy is resolved by the caller's scope builder.

use std::path::Path;

/// Prepare a routed profile's secrets and terminal policy off the loop.
///
/// PARITY: `prepare_profile_runtime_scope` (upstream lines 16-25). `enter_scope`
/// receives the exact home and the secrets just loaded, binds them for the
/// callback, and returns the active terminal policy (ready or refusal) as an
/// owned snapshot. Returns `(secrets, terminal_policy)`.
pub fn prepare_profile_runtime_scope<S, P, L, E>(
    profile_home: &Path,
    load_secrets: L,
    enter_scope: E,
) -> (S, P)
where
    L: FnOnce(&Path) -> S,
    E: FnOnce(&Path, &S) -> P,
{
    let secrets = load_secrets(profile_home);
    let terminal_policy = enter_scope(profile_home, &secrets);
    (secrets, terminal_policy)
}
