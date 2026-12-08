//! Provider-profile predicates the auxiliary client routes on.
//!
//! PARITY: `agent/auxiliary_profile_gates.py` @ a6d60ed (whole module, 31 LOC).
//!
//! Divergences:
//! - The upstream lazy `from providers import get_provider_profile` is a
//!   caller-supplied lookup: `Ok(Some(flag))` is the resolved profile's
//!   `forwards_max_tokens`, `Ok(None)` is no profile, and `Err` is discovery
//!   raising. `hermes_providers::ProviderProfile` has no such flag yet, so no
//!   wire policy is invented here.
//! - Payloads are `serde_json::Value`. Upstream recurses only into dicts, so
//!   arrays and scalars are never traversed.

use serde_json::Value;

/// Normalized reasoning wire keys in a profile payload.
const PROFILE_REASONING_KEYS: &[&str] = &[
    "reasoning",
    "reasoning_effort",
    "thinking",
    "thinking_config",
    "thinkingconfig",
    "thinking_budget",
    "thinkingbudget",
    "enable_thinking",
    "think",
    "verbosity",
];

/// Whether a profile payload contains a reasoning wire control (recursive).
/// PARITY: `contains_profile_reasoning_fields` (upstream lines 14-21).
pub fn contains_profile_reasoning_fields(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    object.iter().any(|(key, nested)| {
        let normalized = key.trim().to_lowercase();
        PROFILE_REASONING_KEYS.contains(&normalized.as_str())
            || contains_profile_reasoning_fields(nested)
    })
}

/// Whether the provider's profile declares that its wire honors an explicit
/// `max_tokens`. Fails closed: a failed lookup or unknown profile is `false`.
/// PARITY: `profile_forwards_max_tokens` (upstream lines 24-31).
pub fn profile_forwards_max_tokens<E>(
    provider_norm: &str,
    lookup: impl FnOnce(&str) -> Result<Option<bool>, E>,
) -> bool {
    match lookup(provider_norm) {
        Ok(Some(forwards_max_tokens)) => forwards_max_tokens,
        Ok(None) | Err(_) => false,
    }
}
