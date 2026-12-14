//! `manage_connections` action `display`: the desktop's browsable connector card.
//!
//! PARITY: tools/connectors/display.py @ a6d60ed (65 LOC). Ports the card's
//! pure data and decision rules: [`OFF_DESKTOP_NOTE`], [`DisplayOperation`]
//! (suggested / said / settle state), [`apply_answer`], [`connected_slugs`],
//! and the settled [`DisplayOperation::result`] shape.
//!
//! Module name: upstream `tools.connectors.display` flattens to
//! `connectors_display`, following the `tools/connectors/portal/errors.py` →
//! `portal_errors` precedent. Bare `display` would collide with future
//! display surfaces.
//!
//! DOCUMENTED DIVERGENCES:
//! - The blocking card lifecycle (`run_display` → `open_and_drive`: the live
//!   session registry, the `op.wake` sleep loop, the deadline/interrupt
//!   watch) is not here. It owns threads and the session registry, which
//!   belong to the operation/session owner; this module owns the card
//!   fragment, the answer rule, and the result computation the lifecycle
//!   calls into.
//! - `request_payload` returns only the display-owned `{"display": ...}`
//!   fragment. The operation envelope (op id, seq, deadline, targets,
//!   tool call id) comes from `ConnectionOperation.request_payload`
//!   (tools/connectors/operation.py), which is not ported yet.
//! - `apply_answer` takes a JSON string exactly like upstream and returns
//!   `Err` on malformed input where upstream raises `json.JSONDecodeError`.
//! - A non-string `said` value (a number, `true`) is ignored; upstream
//!   stringifies it. The card always sends strings, so no real answer
//!   changes behavior.
//! - `connected_slugs` takes connector rows (`{connector, connected}`)
//!   instead of a gateway client: the one `list_connectors` read it needs,
//!   without the network.

use std::collections::BTreeSet;

use serde_json::Value;

/// Returned where no card surface exists; the caller merges it as `note`
/// over the status list (managed.py `_display_result`).
pub const OFF_DESKTOP_NOTE: &str = "The connector card shows only in the Hermes desktop app. Tell the user to connect apps from the desktop app or the portal.";

/// Why a display operation settled. Only the two reasons display.py itself
/// produces or reads; the full contract lives in
/// tools/connectors/contract.py.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplaySettleReason {
    /// The user pressed Continue or typed words in the composer.
    Continue,
    /// The operation deadline passed while the card was open.
    Deadline,
}

impl DisplaySettleReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Continue => "continue",
            Self::Deadline => "deadline",
        }
    }
}

/// The card: an operation with no targets. `suggested` echoes back in the
/// request payload; `said` carries words typed in the composer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DisplayOperation {
    pub suggested: Vec<String>,
    pub said: Option<String>,
    pub settled_by: Option<DisplaySettleReason>,
}

impl DisplayOperation {
    pub fn new(suggested: Vec<String>) -> Self {
        Self {
            suggested,
            said: None,
            settled_by: None,
        }
    }

    pub fn settled(&self) -> bool {
        self.settled_by.is_some()
    }

    /// First-wins settle, mirroring `ConnectionOperation.settle`.
    pub fn settle(&mut self, by: DisplaySettleReason) -> bool {
        if self.settled_by.is_some() {
            return false;
        }
        self.settled_by = Some(by);
        true
    }

    /// The display-owned fragment of the `connection.request` payload.
    /// Upstream merges this over the operation envelope.
    pub fn request_payload(&self) -> Value {
        serde_json::json!({ "display": { "suggested": self.suggested } })
    }

    /// The settled tool result: what is connected now, what changed since
    /// `before`, the suggestion list, the user's words when any, and
    /// `timed_out` only on a deadline settle.
    pub fn result(&self, before: &BTreeSet<String>, after: &BTreeSet<String>) -> Value {
        let mut out = serde_json::json!({
            "connected": after.iter().collect::<Vec<_>>(),
            "newly_connected": after.difference(before).collect::<Vec<_>>(),
            "suggested": self.suggested,
        });
        if let Some(said) = &self.said {
            out["said"] = Value::String(said.clone());
        }
        if self.settled_by == Some(DisplaySettleReason::Deadline) {
            out["timed_out"] = Value::Bool(true);
        }
        out
    }
}

/// One row of a `list_connectors` read: the slug and whether it is connected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorRow {
    pub connector: String,
    pub connected: bool,
}

impl ConnectorRow {
    pub fn new(connector: impl Into<String>, connected: bool) -> Self {
        Self {
            connector: connector.into(),
            connected,
        }
    }
}

/// Lowercased slugs of the connected rows (display.py `connected_slugs`).
/// Unconnected rows contribute nothing, mirroring the upstream
/// `i.get("connected")` filter.
pub fn connected_slugs(rows: &[ConnectorRow]) -> BTreeSet<String> {
    rows.iter()
        .filter(|row| row.connected)
        .map(|row| row.connector.to_lowercase())
        .collect()
}

/// Hand the card's answer to the operation. Words typed in the composer
/// settle it like Continue and come back as `said`; an explicit
/// `{"settled_by": "continue"}` settles with no words.
pub fn apply_answer(operation: &mut DisplayOperation, raw: &str) -> Result<(), serde_json::Error> {
    let answer: Value = serde_json::from_str(raw)?;
    let said = answer
        .get("said")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if !said.is_empty() {
        operation.said = Some(said.to_string());
    }
    let continued = answer.get("settled_by").and_then(Value::as_str)
        == Some(DisplaySettleReason::Continue.as_str());
    if !said.is_empty() || continued {
        operation.settle(DisplaySettleReason::Continue);
    }
    Ok(())
}
