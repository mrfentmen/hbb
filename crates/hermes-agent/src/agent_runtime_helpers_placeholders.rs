//! Interrupt placeholder wording substituted into empty non-final wire rows.
//!
//! PARITY: `agent/agent_runtime_helpers_placeholders.py` @ a6d60ed (whole module).
//!
//! Python keeps these strings in a leaf module so every healing path imports
//! the same wording. Rust publishes them as constants and builds the hidden
//! assistant row as a JSON mapping, the wire shape used by the rest of the
//! agent. The legacy spelling exists only so replay filters can recognise and
//! retire rows poisoned before the wording change; it is never emitted here.

use serde_json::{json, Value};

/// PARITY: `_INTERRUPTED_PLACEHOLDER` (upstream line 16). A structural label,
/// not prose: a short natural-language phrase in this position gets echoed
/// verbatim by the model (#132949).
pub const INTERRUPTED_PLACEHOLDER: &str = "[interrupt: no assistant output for this turn]";

/// PARITY: `_LEGACY_INTERRUPTED_PLACEHOLDER` (upstream line 20). Kept only to
/// identify poisoned replay rows; never used to heal or build a row.
pub const LEGACY_INTERRUPTED_PLACEHOLDER: &str = "[response interrupted]";

/// PARITY: `hidden_interrupt_placeholder_row` (upstream lines 23-26). A fresh
/// assistant row invisible in transcripts but carrying the placeholder as its
/// non-empty `api_content`, so the pre-call sanitizer does not re-heal it.
pub fn hidden_interrupt_placeholder_row() -> Value {
    json!({
        "role": "assistant",
        "content": "",
        "display_kind": "hidden",
        "api_content": INTERRUPTED_PLACEHOLDER,
    })
}
