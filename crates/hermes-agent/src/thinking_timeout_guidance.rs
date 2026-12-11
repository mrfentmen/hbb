//! Thinking-timeout detection and user-facing guidance for reasoning models.
//!
//! PARITY: `agent/thinking_timeout_guidance.py` @ a6d60ed (whole module,
//! lines 1-46). A known reasoning model hitting a transport-layer error
//! before the first content token was almost certainly idle-killed mid-think
//! by the upstream proxy — not a context overflow — so the generic
//! stream-drop guidance in conversation_loop is wrong for that case.
//!
//! Seams: upstream duck-types the classifier's `FailoverReason` via `.value`
//! (avoiding the error_classifier import) — here the reason arrives as the
//! already-extracted `Option<&str>`; and the reasoning allowlist check
//! (`agent.reasoning_timeouts.get_reasoning_stale_timeout_floor(model) is
//! None`) arrives as a closure — that row owns the floor table.

/// Transport-layer failure signatures: the classifier's server-disconnect set
/// plus the OS-level `broken pipe` / `errno 32` the upstream kill surfaces
/// through the OpenAI SDK wrapper.
///
/// PARITY: `_THINKING_TIMEOUT_SUBSTRINGS` (upstream lines 15-18).
const THINKING_TIMEOUT_SUBSTRINGS: &[&str] = &[
    "broken pipe",
    "errno 32",
    "remote protocol",
    "connection reset",
    "connection lost",
    "peer closed",
    "server disconnected",
];

/// True when a reasoning model's thinking phase hit a transport kill.
///
/// PARITY: `is_thinking_timeout` (upstream lines 21-39). All must hold: the
/// classified reason is the `timeout` FailoverReason (`classified_reason` is
/// its `.value`, `None` when absent), the model is in the reasoning allowlist
/// (`has_stale_timeout_floor`), and the error message carries a
/// transport-kill substring. The caller gates on the error having no HTTP
/// `status_code`. A missing/empty error message matches nothing.
pub fn is_thinking_timeout(
    classified_reason: Option<&str>,
    model: &str,
    error_msg: Option<&str>,
    has_stale_timeout_floor: impl Fn(&str) -> bool,
) -> bool {
    if classified_reason != Some("timeout") {
        return false;
    }
    if !has_stale_timeout_floor(model) {
        return false;
    }
    let lowered = error_msg.unwrap_or("").to_lowercase();
    THINKING_TIMEOUT_SUBSTRINGS
        .iter()
        .any(|pattern| lowered.contains(pattern))
}

/// User-facing guidance appended to the final response: easiest fix first
/// (`/reasoning low`), the config knob last. `model` is used verbatim in the
/// config path so it is copy-pasteable; `model_label` is the optional prose
/// name.
///
/// PARITY: `build_thinking_timeout_guidance` (upstream lines 41-51);
/// `display_home` is `hermes_constants.display_hermes_home()`'s value (that
/// row's seam).
pub fn build_thinking_timeout_guidance(
    provider: &str,
    model: &str,
    model_label: Option<&str>,
    display_home: &str,
) -> String {
    let label = model_label.unwrap_or(model);
    format!(
        "{label} was thinking for so long that the connection timed out before it wrote anything \
(common for reasoning models behind cloud gateways such as NVIDIA NIM, OpenAI, Anthropic, \
DeepSeek). Easiest fixes: `/reasoning low`, or switch to a faster model with /model. \
Advanced: set `providers.{provider}.models.{model}.stale_timeout_seconds: 900` in \
`{display_home}/config.yaml` to allow a longer wait."
    )
}
