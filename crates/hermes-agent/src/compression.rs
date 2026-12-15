//! Context compression: the upstream contract (task 53) and the
//! port gate (task 54).
//!
//! # The upstream compression contract, from this repo's evidence
//!
//! Researched 2026-12-05 from `research/config-keys.txt`,
//! `research/config-shape.txt`, SPEC.md, and the ported modules named
//! below. Nothing here is invented; where the repo's evidence stops,
//! the gap is stated as a gap.
//!
//! **Trigger.** Upstream config carries a `compression` map with
//! `enabled` (bool), `threshold` (float: the fraction of the model's
//! context length at which compression fires), `target_ratio`
//! (float: the size compression aims to reach), and `max_attempts`
//! (int). The threshold is overridden per model by
//! `crate::auxiliary_client::compression_threshold_for_model`:
//! Arcee Trinity Thinking gets 0.75, Codex GPT-5.4/5.5 gets 0.85 when
//! `compression.codex_gpt55_autoraise` is on, Codex Spark gets 0.70;
//! anything else keeps the configured threshold.
//!
//! **Protection.** `compression.protect_first_n` and
//! `compression.protect_last_n` (ints) shield the head and tail of the
//! history, and `compression.min_tail_user_messages` (int) guarantees
//! a minimum number of recent user messages survives.
//!
//! **Prune pass.** Separate from summarization, upstream prunes tool
//! results by size: `compression.proactive_prune_tokens`,
//! `compression.proactive_prune_min_result_chars`, and
//! `compression.proactive_prune_min_reclaim_tokens` (ints), plus idle
//! and hygiene timers (`compression.idle_compact_after_seconds`,
//! `compression.hygiene_max_turn_hold_seconds`).
//!
//! **Reporting.** A compression run is user-visible:
//! `compression.progress_notices` (bool) gates notices,
//! `compression.checkpoint_required` (bool) gates a checkpoint before
//! compressing, and the ported
//! `crate::manual_compression_feedback` module shows the report shape:
//! approximate request size in tokens before and after, a dropped
//! message count, and aborted / summary-fallback / error signals.
//! Sessions record compression lineage (SPEC.md's session surface
//! lists it beside title changes and rewind). Provider-specific
//! compact paths exist for Codex (`compression.codex_app_server_auto`,
//! `compression.codex_responses_native`,
//! `compression.codex_responses_compact_threshold`).
//!
//! **Unknowns.** The summarizer's prompt text, the model upstream
//! picks to write the summary, and the exact point in the turn where
//! the trigger is evaluated are not in this repo's evidence. The port
//! must take them from the Python oracle when it lands; until then
//! they are open questions, not values to guess.
//!
//! **The gate.** SPEC.md §11: "No fake compression summary.
//! Compression lands only with the real contract." So this module is
//! only the flag: [`CompressionSettings`] defaults to off in this
//! port — a deliberate divergence from upstream's config default,
//! because the summarizer behind the flag does not exist here yet —
//! and [`request_compression`] refuses, by name, when the flag is on.
//! Truncation (see [`crate::context::enforce_budget`]) is the only
//! size control this port ships.

/// The port's compression default: off until the real port lands
/// (task 54).
pub const COMPRESSION_ENABLED_DEFAULT: bool = false;

/// The compression feature flag (task 54).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompressionSettings {
    pub enabled: bool,
}

impl Default for CompressionSettings {
    fn default() -> Self {
        CompressionSettings {
            enabled: COMPRESSION_ENABLED_DEFAULT,
        }
    }
}

/// The outcome of [`request_compression`] when the flag is off: no
/// compression was requested, and the context passes through
/// unchanged (truncation remains the caller's size control).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionStatus {
    Disabled,
}

/// Compression refusal: the flag is on but the real port has not
/// landed. Asking for compression fails loudly instead of returning a
/// fake summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionError {
    NotPorted,
}

impl std::fmt::Display for CompressionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CompressionError::NotPorted => write!(
                f,
                "context compression is not ported yet; the compression flag \
                 stays off until the real port lands"
            ),
        }
    }
}

impl std::error::Error for CompressionError {}

/// Ask for context compression under the port gate (task 54).
///
/// Flag off: returns [`CompressionStatus::Disabled`] and nothing is
/// compressed. Flag on: returns [`CompressionError::NotPorted`] —
/// never a fabricated summary.
pub fn request_compression(
    settings: &CompressionSettings,
) -> Result<CompressionStatus, CompressionError> {
    if settings.enabled {
        Err(CompressionError::NotPorted)
    } else {
        Ok(CompressionStatus::Disabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_defaults_to_off() {
        assert!(!CompressionSettings::default().enabled);
    }

    #[test]
    fn flag_off_is_a_clean_no_op() {
        assert_eq!(
            request_compression(&CompressionSettings::default()),
            Ok(CompressionStatus::Disabled)
        );
    }

    #[test]
    fn flag_on_refuses_by_name_until_the_port_lands() {
        let err = request_compression(&CompressionSettings { enabled: true }).unwrap_err();
        assert_eq!(err, CompressionError::NotPorted);
        assert!(err.to_string().contains("not ported yet"));
    }
}
