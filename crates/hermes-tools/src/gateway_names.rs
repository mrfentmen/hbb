//! Model-facing connector tool name codec, ported from
//! `tools/connectors/gateway/names.py` @ a6d60ed.
//!
//! Chosen Rust file name: `gateway_names.rs` (no collision in
//! `crates/hermes-tools/src/`; mirrors `portal_errors.rs`, which ports
//! `tools/connectors/portal/errors.py`). Compose and parse bridge names only
//! here. The composed-name collision resolves prefixed vendor slugs first
//! everywhere.
//!
//! DOCUMENTED DIVERGENCE: upstream `is_connector_name`/`parse_connector_name`
//! accept any object and return `False`/`None` for non-strings. Rust takes
//! `&str`, so non-string inputs are rejected by the type system at the call
//! site instead of at runtime.

/// Prefix for every model-facing connector tool name.
pub const CONNECTOR_NAME_PREFIX: &str = "connectors__";

/// Planner sentinel, not a callable connector name.
pub const CONNECTOR_BATCH_SENTINEL: &str = "connectors__execute";

/// Parsed `connectors__<connector>__<tool>` name; `raw` is the input text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorName {
    pub raw: String,
    pub connector: String,
    pub tool: String,
}

/// Prefix match only; malformed names are rejected by the parser.
pub fn is_connector_name(name: &str) -> bool {
    name.starts_with(CONNECTOR_NAME_PREFIX)
}

/// Bounded split so tool slugs retain internal underscores. Never raises:
/// malformed input yields `None`.
pub fn parse_connector_name(name: &str) -> Option<ConnectorName> {
    let mut parts = name.splitn(3, "__");
    let (prefix, connector, tool) = (parts.next()?, parts.next()?, parts.next()?);
    if prefix != "connectors" || connector.is_empty() || tool.is_empty() {
        return None;
    }
    Some(ConnectorName {
        raw: name.to_string(),
        connector: connector.to_string(),
        tool: tool.to_string(),
    })
}

/// Compose a model-facing name, stripping only the exact
/// `{CONNECTOR.to_uppercase()}_` toolkit prefix from the vendor slug.
pub fn format_connector_name(connector: &str, tool: &str) -> String {
    let prefix = format!("{}_", connector.to_uppercase());
    let stripped = tool.strip_prefix(prefix.as_str()).unwrap_or(tool);
    format!("{CONNECTOR_NAME_PREFIX}{connector}__{stripped}")
}

/// Try the stripped conventional prefix before a literal vendor slug.
pub fn vendor_slug_candidates(connector: &str, tool: &str) -> (String, String) {
    (format!("{}_{}", connector.to_uppercase(), tool), tool.to_string())
}
