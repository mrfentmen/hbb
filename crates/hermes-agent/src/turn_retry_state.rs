//! Per-attempt recovery bookkeeping for the conversation turn loop.
//!
//! PARITY: `agent/turn_retry_state.py` @ a6d60ed (whole module, lines 1-62).
//!
//! A fresh instance is created per `api_call_count` iteration; each one-shot
//! guard fires at most once, and the `restart_with_*` signals tell the loop to
//! rebuild and retry. Loop-control (`retry_count`, `max_retries`) stays as plain
//! loop locals.

// Task 29 (vibe-2 W2): the no-mock audit for retry code is the CI xtask
// `scan-no-mock` over this module and the `Retry` arm of `event.rs`; both are
// plain state bookkeeping — no provider/client construction, no fixture
// selection — so they pass by construction. Task 28: no retry test touches a
// live provider (pure serde and in-process state tests only).
// Task 30 (vibe-2 W2): the secret scan for retry fixtures is the CI xtask
// `scan-secrets` over this module — the state holds only flags and ids, and
// the fixture strings in tests are non-secret sentinels, so there is nothing
// credential-shaped to flag.

/// The complete field contract in upstream declaration order, mirroring
/// `dataclasses.fields(TurnRetryState)`.
pub const TURN_RETRY_STATE_FIELDS: [&str; 26] = [
    "codex_auth_retry_attempted",
    "anthropic_auth_retry_attempted",
    "nous_auth_retry_attempted",
    "nous_paid_entitlement_refresh_attempted",
    "welcome_model_switch_attempted",
    "welcome_route_heal_attempted",
    "provider_auth_refresh_attempted",
    "provider_stale_refresh_attempted",
    "vertex_auth_retry_attempted",
    "thinking_sig_retry_attempted",
    "invalid_encrypted_content_retry_visit",
    "native_compaction_reject_retry_attempted",
    "image_shrink_retry_attempted",
    "multimodal_tool_content_retry_attempted",
    "reasoning_mandatory_retry_visit",
    "oauth_1m_beta_retry_attempted",
    "llama_cpp_grammar_retry_attempted",
    "primary_recovery_attempted",
    "has_retried_429",
    "affordable_402_clamp_attempted",
    "auth_failover_attempted",
    "auto_recovery_cycles_used",
    "restart_with_compressed_messages",
    "restart_with_length_continuation",
    "restart_with_rebuilt_messages",
    "restart_with_redirected_messages",
];

/// One-shot recovery guards plus restart signals for a single API-call attempt.
///
/// PARITY: `TurnRetryState` (upstream lines 8-62). Boolean fields default to
/// `false`; visit counters and `auto_recovery_cycles_used` default to their
/// Python `None` / `0` values. Declaration order matches upstream.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TurnRetryState {
    // Per-provider OAuth / credential refresh guards.
    pub codex_auth_retry_attempted: bool,
    pub anthropic_auth_retry_attempted: bool,
    pub nous_auth_retry_attempted: bool,
    pub nous_paid_entitlement_refresh_attempted: bool,
    // Nous free tier: one model move after `model_not_free`, and one route
    // re-read after a wrong-host refusal (`anon_on_paid_host`).
    pub welcome_model_switch_attempted: bool,
    pub welcome_route_heal_attempted: bool,
    // Provider-profile runtime refresh: one 401 refresh and one stale-credential
    // refresh are separate single-shot guards.
    pub provider_auth_refresh_attempted: bool,
    pub provider_stale_refresh_attempted: bool,
    pub vertex_auth_retry_attempted: bool,

    // Format / payload recovery guards.
    pub thinking_sig_retry_attempted: bool,
    /// Route visit the encrypted-content repair was spent on; `None` re-arms.
    pub invalid_encrypted_content_retry_visit: Option<i64>,
    pub native_compaction_reject_retry_attempted: bool,
    pub image_shrink_retry_attempted: bool,
    pub multimodal_tool_content_retry_attempted: bool,
    /// Route visit the mandatory-reasoning repair was spent on; `None` re-arms.
    pub reasoning_mandatory_retry_visit: Option<i64>,
    pub oauth_1m_beta_retry_attempted: bool,
    pub llama_cpp_grammar_retry_attempted: bool,

    // Transport / rate-limit recovery.
    pub primary_recovery_attempted: bool,
    pub has_retried_429: bool,
    /// Credit-limited 402 already retried with a lowered output cap.
    pub affordable_402_clamp_attempted: bool,
    /// Persistent 401/403 already escalated to the fallback chain once.
    pub auth_failover_attempted: bool,
    /// Post-exhaustion auto-recovery cycles spent on this API call.
    pub auto_recovery_cycles_used: i64,

    // Restart signals read by the outer loop after the attempt.
    pub restart_with_compressed_messages: bool,
    pub restart_with_length_continuation: bool,
    /// A fallback activation rolled partial content off `messages`.
    pub restart_with_rebuilt_messages: bool,
    /// A user correction cancelled the in-flight request.
    pub restart_with_redirected_messages: bool,
}

impl TurnRetryState {
    /// Field names in declaration order.
    ///
    /// PARITY: `dataclasses.fields(TurnRetryState)` names.
    pub fn field_names() -> impl Iterator<Item = &'static str> {
        TURN_RETRY_STATE_FIELDS.iter().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_dataclass() {
        let state = TurnRetryState::default();
        assert!(!state.codex_auth_retry_attempted);
        assert!(!state.welcome_model_switch_attempted);
        assert!(!state.provider_auth_refresh_attempted);
        assert!(!state.native_compaction_reject_retry_attempted);
        assert!(!state.affordable_402_clamp_attempted);
        assert!(!state.restart_with_redirected_messages);
        assert_eq!(state.invalid_encrypted_content_retry_visit, None);
        assert_eq!(state.reasoning_mandatory_retry_visit, None);
        assert_eq!(state.auto_recovery_cycles_used, 0);
    }

    #[test]
    fn field_names_follow_the_declaration_order() {
        let names: Vec<&str> = TurnRetryState::field_names().collect();
        assert_eq!(names, TURN_RETRY_STATE_FIELDS.to_vec());
    }
}
