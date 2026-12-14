//! Colon-config secret-name vocabulary and the labelled field-dump shape.
//!
//! PARITY: `agent/redaction/field_dumps.py` @ a6d60ed (whole module, lines
//! 1-56). A script that prints secret records one field per line
//! (`field password: CONCEALED = "v"`, the usual 1Password Connect dump) puts
//! a label before the key and a type between the colon and the value, so the
//! line-anchored YAML pass never sees the value (#157615). Only the explicit
//! `field` / `db field` label is accepted; the YAML pass's prose anchor stays
//! strict. The pass runs outside the source-code and URL gates of the
//! assignment passes: a script that prints the dump runs as `python
//! dump.py`, whose output takes the `code_file` path.
//!
//! Divergences: the module file is flat (`redaction_field_dumps.rs`), like
//! the `checkpoint_refs.rs` precedent for a nested upstream module, because
//! `redaction.rs` (the package facade, a separate open PR) owns the
//! `redaction` module name. The two borrowed constants are inlined here
//! until their rows land (`_LINE_NUMBER_GUTTER` from
//! `agent/redact_credential_stores.py` line 16, `_DSN_PW_PLACEHOLDER_RE`
//! from `agent/redact_db_url.py` line 13 — same patterns verbatim). The
//! upstream regex uses possessive quantifiers (`*+`, `++`); the `regex`
//! crate has no backtracking, so the greedy forms find the same
//! leftmost-first match on these alternations without the possessive
//! guarantee — documented, and covered by the escaped/doubled quote tests.
//! The key/value policy helpers are agent.redact's own, passed in by its
//! caller so this module never imports the facade back.

use std::sync::LazyLock;

use regex::Regex;

/// PARITY: `_YAML_CFG_NAMES` (upstream lines 16-19): the secret-name
/// vocabulary, inlined into the field pattern.
const YAML_CFG_NAMES: &str = r"(?:api[ _.\-]?key|token|secret|passwd|password|credential|client[ _.\-]?key[ _.\-]?data|(?:private|signing|encryption|master|hmac)[ _.\-]?key)";

/// PARITY: `_LINE_NUMBER_GUTTER` (`agent/redact_credential_stores.py` line 16).
const LINE_NUMBER_GUTTER: &str = r"(?:[0-9]+(?:[|:\-]|\t)[ \t]*)?";

/// PARITY: `_DSN_PW_PLACEHOLDER_RE` (`agent/redact_db_url.py` line 13):
/// docs-placeholder values (`<your token>`, `${API_KEY}`, `%VAR%`) are not
/// credentials. Anchored: upstream matches with `fullmatch`.
static DSN_PW_PLACEHOLDER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:<(?:[a-z][a-z_ -]*|[A-Z][A-Z_ -]*)>|\$\{?[A-Z_][A-Z0-9_]*\}?|%[A-Z_][A-Z0-9_]*%)$",
    )
    .unwrap()
});

/// PARITY: `_LABELLED_FIELD_RE` (upstream lines 21-28): the labelled
/// field-dump shape — an optional line-number gutter, the explicit
/// `field`/`db field` label, a secret-naming key, a typed or bare colon
/// separator, and the value (quoted with escapes or `''` doublings, angle
/// bracketed, `${...}`, or a bare run).
static LABELLED_FIELD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        "(?im)(^[ \t]{{0,64}}{LINE_NUMBER_GUTTER}(?:db[ \t]{{1,8}})?field[ \t]{{1,8}}\
[A-Za-z0-9_.\\-]{{0,64}}{YAML_CFG_NAMES}[A-Za-z0-9_.\\-]{{0,64}})\
(:[ \t]{{0,16}}(?:[A-Za-z][A-Za-z0-9_\\[\\],.]{{0,63}}[ \t]{{0,16}}=[ \t]{{0,16}}|(?=['\"])))\
(\"(?:\\\\[^\\r\\n]|[^\\\"\\\\\\r\\n])*|'(?:''|[^'\\r\\n])*|['\"][^\\r\\n]*\
|<[^<>\\r\\n]{{1,128}}>|\\$\\{{[^}}\\r\\n]{{1,128}}\\}}|[^\\s&]+)"
    ))
    .unwrap()
});

/// Mask the value of each labelled field dump whose key names a secret; keep
/// the rest verbatim.
///
/// PARITY: `redact_labelled_fields` (upstream lines 31-56). The key/value
/// policy helpers are agent.redact's own, passed in by its caller so this
/// module never imports the facade back: `mask` renders a redacted value,
/// `key_has_secret_keyword`/`has_password_keyword` read the key,
/// `should_redact_assignment(key, value, check_keyword)` is the assignment
/// policy. A typed dump's `= value` is judged as a token value
/// (`api_token`), whatever its key's name exemptions. Empty, docs-placeholder
/// and Helm/Jinja values are not credentials (the YAML pass's rule).
pub fn redact_labelled_fields(
    text: &str,
    mask: impl Fn(&str) -> String,
    key_has_secret_keyword: impl Fn(&str) -> bool,
    has_password_keyword: impl Fn(&str) -> bool,
    should_redact_assignment: impl Fn(&str, &str, bool) -> bool,
) -> String {
    if !text.contains(':') {
        return text.to_owned();
    }
    LABELLED_FIELD_RE
        .replace_all(text, |caps: &regex::Captures| {
            let key = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let sep = caps.get(2).map(|m| m.as_str()).unwrap_or("");
            let value = caps.get(3).map(|m| m.as_str()).unwrap_or("");
            let quote = if value.len() >= 2 {
                let first = value.as_bytes()[0];
                let last = value.as_bytes()[value.len() - 1];
                if (first == b'"' || first == b'\'') && first == last {
                    first as char
                } else {
                    '\0'
                }
            } else {
                '\0'
            };
            let inner = if quote != '\0' {
                &value[1..value.len() - 1]
            } else {
                value
            };
            // Empty, docs-placeholder and Helm/Jinja values are not
            // credentials (the YAML pass's rule).
            if inner.is_empty()
                || DSN_PW_PLACEHOLDER_RE.is_match(inner)
                || (inner.starts_with("{{") && inner.ends_with("}}"))
            {
                return caps.get(0).map(|m| m.as_str()).unwrap_or("").to_owned();
            }
            if !key_has_secret_keyword(key) {
                return caps.get(0).map(|m| m.as_str()).unwrap_or("").to_owned();
            }
            // A typed dump's `= value` is judged as a token value, whatever
            // its key's name exemptions.
            let policy_key = if sep.contains('=') && !has_password_keyword(key) {
                "api_token"
            } else {
                key
            };
            if !should_redact_assignment(policy_key, inner, true) {
                return caps.get(0).map(|m| m.as_str()).unwrap_or("").to_owned();
            }
            if quote != '\0' {
                format!("{key}{sep}{quote}{}{quote}", mask(inner))
            } else {
                format!("{key}{sep}{}", mask(inner))
            }
        })
        .to_string()
}
