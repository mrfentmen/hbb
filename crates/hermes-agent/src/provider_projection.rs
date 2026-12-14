//! Fold an agent-as-provider's own activity back into Hermes' turn state.
//!
//! PARITY: `agent/provider_projection.py` @ a6d60ed (whole module, lines
//! 1-47). Agent providers (ACP CLI shims, the codex app-server) run their own
//! tools, so that work must never come back as pending `tool_calls` (Hermes
//! would re-run it) — but the self-improvement loop (replays `messages`) and
//! the skill-review nudge (`_iters_since_skill` counter) go blind if it is
//! merely summarised into `reasoning`. The client hands back
//! `hermes_projected_messages` (completed assistant/tool rows) and
//! `hermes_provider_tool_iterations` on the completion object; this helper
//! applies them append-only via `append_message` (timestamped, persisted).
//! Ordinary OpenAI-compatible clients set neither and are unaffected.
//!
//! Seams: the response arrives as the completion JSON; the timestamp stamping
//! (`agent/message_metadata.append_message`/`stamp_message_timestamp` — that
//! row's job) arrives as a closure applied to each spliced row. Tolerates
//! absent/garbage attributes so a third-party OpenAI-compatible client can't
//! break the turn.

use serde_json::Value;

/// Append the provider's projected history rows and tick the nudge counter.
///
/// PARITY: `splice_provider_projection` (upstream lines 25-47). Reads
/// `hermes_projected_messages` (a list; non-object rows are dropped) and
/// `hermes_provider_tool_iterations` (coerced the way Python's `int(... or
/// 0)` is: numbers truncate, `true`/`false` are 1/0, numeric strings parse,
/// everything else is 0). Returns the number of rows spliced.
pub fn splice_provider_projection(
    messages: &mut Vec<Value>,
    response: &Value,
    provider: Option<&str>,
    iters_since_skill: &mut u64,
    mut stamp: impl FnMut(Value) -> Value,
) -> usize {
    let projected = response.get("hermes_projected_messages");
    let rows: Vec<&Value> = projected
        .and_then(|value| value.as_array())
        .map(|list| list.iter().filter(|row| row.is_object()).collect())
        .unwrap_or_default();
    for row in &rows {
        messages.push(stamp((*row).clone()));
    }
    if !rows.is_empty() {
        log::debug!(
            "spliced {} provider-projected transcript row(s) from {}",
            rows.len(),
            provider.unwrap_or("?"),
        );
    }

    let iterations = response
        .get("hermes_provider_tool_iterations")
        .and_then(|value| match value {
            // Python int(): floats truncate toward zero; bools are 1/0;
            // strings parse or fail to 0. A too-large integer loses precision
            // through f64 — documented divergence from Python's bignums.
            Value::Number(number) => number.as_f64().map(|value| value as i64),
            Value::Bool(flag) => Some(i64::from(*flag)),
            Value::String(text) => text.trim().parse::<i64>().ok(),
            _ => None,
        })
        .unwrap_or(0);
    if iterations > 0 {
        *iters_since_skill += iterations as u64;
    }

    rows.len()
}
