//! Rule text and helpers for the compaction summarizer prompt.
//!
//! PARITY: `agent/context_compressor_prompt_rules.py` @ a6d60ed (whole module,
//! 34 LOC). Compression sheds qualifier words first, so an untested hypothesis
//! either hardens into a fact the resumed agent acts on or disappears with the
//! investigative thread. Both strings go into the summarizer prompt only —
//! never the system prompt or the persisted handoff prefix — so the cached
//! prefix is untouched.
//!
//! Divergence (documented here; the real contract is still the gate in
//! [`crate::compression`]): upstream `_today_for_prompt` resolves the profile's
//! configured IANA timezone through `hermes_time.now()`. This module has no
//! config access in this port, so [`today_for_prompt`] uses the local timezone
//! (`chrono::Local`, which honours `TZ`) — upstream's fallback when no zone is
//! configured. Profile-configured zones remain a gap until config plumbing
//! reaches the summarizer.

use std::time::{SystemTime, UNIX_EPOCH};

use chrono::TimeZone;

/// Upstream `UNVERIFIED_SECTION_HEADING`.
pub const UNVERIFIED_SECTION_HEADING: &str = "## Unverified / Working Hypotheses";

/// Upstream `EPISTEMIC_STANCE_RULE`, byte-for-byte: the heading is inlined as
/// upstream's f-string did, and the trailing space after the final period is
/// kept. The em dash before `<basis>` is U+2014.
pub const EPISTEMIC_STANCE_RULE: &str = concat!(
    "Never restate an uncertain claim (suspicion, hypothesis, unverified inference) as fact: list ",
    "each under ## Unverified / Working Hypotheses as \"UNVERIFIED: <claim> — <basis>\". ",
);

/// Upstream `UNVERIFIED_HYPOTHESES_SECTION`: two leading newlines, the
/// heading, then the one-label-per-line output template with its explicit
/// `None.` case.
pub const UNVERIFIED_HYPOTHESES_SECTION: &str = concat!(
    "\n\n## Unverified / Working Hypotheses\n",
    "[UNVERIFIED: <claim> — <basis so far>, one per line. If none, write \"None.\"]",
);

/// Upstream `_today_for_prompt`: date-only (`%Y-%m-%d`) in the user's timezone
/// for temporal anchoring, and `""` on clock failure. The compaction summary
/// is a mid-conversation message outside the cached prefix, so this date never
/// affects prompt-cache stability.
pub fn today_for_prompt() -> String {
    today_for_prompt_at(SystemTime::now())
}

/// Explicit-clock form of [`today_for_prompt`], the Rust equivalent of
/// monkeypatching `hermes_time.now()` in the upstream tests. A clock before the
/// Unix epoch or an unrepresentable local time fails open to `""`; an ambiguous
/// local time (DST fold) resolves to the earlier instant.
pub fn today_for_prompt_at(now: SystemTime) -> String {
    let Ok(since_epoch) = now.duration_since(UNIX_EPOCH) else {
        return String::new();
    };
    let Ok(secs) = i64::try_from(since_epoch.as_secs()) else {
        return String::new();
    };
    chrono::Local
        .timestamp_opt(secs, since_epoch.subsec_nanos())
        .earliest()
        .map(|date| date.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}
