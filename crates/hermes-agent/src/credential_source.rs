//! Name a callable API key's credential source without calling it.
//!
//! PARITY: `agent/credential_source.py` @ a6d60ed (whole module, lines 1-57).
//! A callable `api_key` mints a bearer on first use (Entra ID, Vertex OAuth,
//! a custom provider's `key_cmd`, MiniMax OAuth). Display paths (`/config`,
//! the agent's key banner) must say which kind it is, but calling it would
//! mint a token just to mask it. Each builder tags the callable it returns
//! with a source; display reads the tag through one source-to-label table.
//! An untagged callable gets a neutral label, never another vendor's name.
//!
//! Divergence: upstream tags a callable with a dynamic attribute
//! (`setattr(..., SOURCE_ATTR, ...)`, read back with `getattr` — reading
//! never invokes the callable). Rust has no dynamic attributes; the source
//! is part of the credential's type, so the tag/read mechanics disappear and
//! what ports is the contract: the source vocabulary, the one
//! source-to-label table both display surfaces resolve through, and the
//! neutral label for an untagged/unknown source. The i18n resolution
//! (`agent.i18n.t`) is that row's; this module returns the label KEY.

/// PARITY: the source constants (upstream lines 14-17).
pub const ENTRA_ID: &str = "entra-id";
pub const VERTEX_OAUTH: &str = "vertex-oauth";
pub const KEY_CMD: &str = "key-cmd";
pub const MINIMAX_OAUTH: &str = "minimax-oauth";

/// PARITY: `SOURCE_ATTR` (upstream line 20) — the Python attribute name,
/// kept for provenance; the Rust credential model carries the source in its
/// type instead.
pub const SOURCE_ATTR: &str = "hermes_credential_source";

/// PARITY: `UNKNOWN_LABEL_KEY` (upstream line 29) — the neutral label; an
/// untagged callable never gets another vendor's name.
pub const UNKNOWN_LABEL_KEY: &str = "cli.config.token_provider";

/// PARITY: `SOURCE_LABEL_KEYS` (upstream lines 23-28): credential source ->
/// i18n key; both display surfaces resolve labels here.
pub const SOURCE_LABEL_KEYS: &[(&str, &str)] = &[
    (ENTRA_ID, "cli.config.microsoft_entra_id"),
    (VERTEX_OAUTH, "cli.config.google_vertex_oauth"),
    (KEY_CMD, "cli.config.key_cmd_token"),
    (MINIMAX_OAUTH, "cli.config.minimax_oauth"),
];

/// The i18n key for a callable key's source (neutral when untagged/unknown).
///
/// PARITY: `SOURCE_LABEL_KEYS.get(credential_source(key) or "",
/// UNKNOWN_LABEL_KEY)` (upstream line 57): `None`/unknown source -> the
/// neutral `cli.config.token_provider` key.
pub fn source_label_key(source: Option<&str>) -> &'static str {
    SOURCE_LABEL_KEYS
        .iter()
        .find(|(name, _)| Some(*name) == source)
        .map(|(_, key)| *key)
        .unwrap_or(UNKNOWN_LABEL_KEY)
}

/// The source tag of a string key or an untagged callable is `None`; a known
/// source tag passes through only when it names a source this module knows.
///
/// PARITY: `credential_source` (upstream lines 43-48): a string key or a
/// non-callable returns `None`; a tag that is not a string returns `None`.
/// With typed credentials the None cases are unrepresentable; what ports is
/// the unknown-tag fall-through to the neutral label
/// ([`source_label_key`]).
pub fn credential_source(key_source: Option<&str>) -> Option<&'static str> {
    SOURCE_LABEL_KEYS
        .iter()
        .find(|(name, _)| Some(*name) == key_source)
        .map(|(name, _)| *name)
}
