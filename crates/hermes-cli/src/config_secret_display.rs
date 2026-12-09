//! Masking of credential-shaped config values before `hermes config`
//! prints them.
//!
//! PARITY: `hermes_cli/config_secret_display.py` @ a6d60ed (whole
//! module), with `mask_secret` from `agent/redact.py:914-923` and the
//! key tables from `hermes_cli/config.py:2718-2728, 870-878`.
//! `print` bypasses the logging redactor and opaque tokens miss the
//! vendor-prefix regexes, so structural masking is required.
//!
//! Note: `hermes-config::mask` is a separate, simpler surface
//! (`****` replacement, no env-placeholder exemption, no mask_secret
//! head/tail shape). This module is the upstream display redaction;
//! the two coexist because their callers differ.

use serde_json::{Map, Value};

/// Key names (case-insensitive, exact match) whose VALUE is a credential
/// and must be masked before printing any config dict. Exact-match so
/// `token_count` / `secret_santa` stay visible. Bare `auth` is
/// deliberately absent: `mcp_servers.<s>.auth: oauth` is a documented
/// mode enum.
///
/// PARITY: `_SECRET_CONFIG_KEYS` (config.py:2718).
pub const SECRET_CONFIG_KEYS: &[&str] = &[
    "api_key", "apikey", "key", "token", "access_token", "refresh_token", "id_token",
    "secret", "client_secret", "password", "passwd", "authorization", "private_key",
    "bearer", "jwt",
];

/// Env-map shapes and the suffixes `.env` routing recognises.
/// Suffix-only so `token_count` stays visible.
///
/// PARITY: `_SECRET_CONFIG_KEY_SUFFIXES` (config.py:2724).
pub const SECRET_CONFIG_KEY_SUFFIXES: &[&str] = &[
    "_api_key", "_token", "_secret", "_password", "_key", "_access_key",
];

/// `.env`-routed keys are credentials by default; these suffixes name
/// the non-secret exceptions (`TERMINAL_SSH_HOST`, `TOOL_GATEWAY_URL`,
/// `BROWSERBASE_PROJECT_ID`).
///
/// PARITY: `_NON_SECRET_KEY_SUFFIXES` (config.py:2727).
pub const NON_SECRET_KEY_SUFFIXES: &[&str] = &["_url", "_host", "_user", "_id", "_domain", "_scheme"];

/// Env var names `hermes config set` routes to `.env` by exact name.
///
/// PARITY: the `_ENV_CONFIG_KEYS` members that are credential-shaped
/// (`_API_KEY`/`_TOKEN`/`_SECRET` suffixes and `TERMINAL_SSH*` are
/// matched by rule in [`is_env_config_key`]; the exact-name set in
/// config.py:840-868 is enumerated here for the names it decides).
pub const ENV_CONFIG_KEYS: &[&str] = &[
    "TELEGRAM_BOT_TOKEN", "DISCORD_BOT_TOKEN", "SLACK_BOT_TOKEN", "SLACK_APP_TOKEN",
    "GITHUB_TOKEN", "TAVILY_API_KEY", "PERPLEXITY_API_KEY", "API_SERVER_KEY",
    "BROWSERBASE_API_KEY", "BROWSER_USE_API_KEY", "FAL_KEY", "SUDO_PASSWORD",
];

/// Whether `hermes config set` routes this credential-shaped key to
/// `.env`. Non-secret env settings take the plain `.env` path.
///
/// PARITY: `_is_env_config_key` (config.py:870) — dotted keys never route.
pub fn is_env_config_key(key: &str) -> bool {
    if key.contains('.') {
        return false;
    }
    let upper = key.to_ascii_uppercase();
    ENV_CONFIG_KEYS.contains(&upper.as_str())
        || upper.ends_with("_API_KEY")
        || upper.ends_with("_TOKEN")
        || upper.ends_with("_SECRET")
        || upper.starts_with("TERMINAL_SSH")
}

/// Whether the LAST segment of a config key names a credential value.
/// Header names (`mcp_servers.<s>.headers.X-API-Key`) are folded to
/// snake_case before matching.
///
/// PARITY: `_is_secret_config_key` (config.py:2731).
pub fn is_secret_config_key(key: &str) -> bool {
    let leaf = key
        .rsplit('.')
        .next()
        .unwrap_or(key)
        .to_ascii_lowercase()
        .replace('-', "_");
    if is_env_config_key(key) {
        return !NON_SECRET_KEY_SUFFIXES
            .iter()
            .any(|suffix| leaf.ends_with(suffix));
    }
    SECRET_CONFIG_KEYS.contains(&leaf.as_str())
        || SECRET_CONFIG_KEY_SUFFIXES
            .iter()
            .any(|suffix| leaf.ends_with(suffix))
}

/// `^\$\{[A-Za-z_][A-Za-z0-9_]*\}$` — a whole-value `${ENV}` placeholder
/// is a reference, not a secret, and prints as-is.
///
/// PARITY: `_ENV_PLACEHOLDER_RE` (config.py:2728).
pub fn is_env_placeholder(text: &str) -> bool {
    let Some(inner) = text
        .strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
    else {
        return false;
    };
    let mut chars = inner.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Mask a secret for display: `sk-p...7890`; shorter than the floor
/// (after control-byte stripping) -> `***`; falsy (after stripping) ->
/// `""`.
///
/// PARITY: `mask_secret(value, head=4, tail=4, floor=12,
/// placeholder="***", empty="")` (redact.py:914).
pub fn mask_secret(value: &str) -> String {
    let stripped: String = value.chars().filter(|c| !is_display_control(*c)).collect();
    if stripped.is_empty() {
        return String::new();
    }
    if stripped.chars().count() < 12 {
        return "***".to_string();
    }
    let head: String = stripped.chars().take(4).collect();
    let tail: String = stripped
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{head}...{tail}")
}

fn is_display_control(c: char) -> bool {
    matches!(c,
        '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{200b}'..='\u{200f}'
        | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}')
}

/// Display text of a scalar that must be masked under a secret key, or
/// `""`. YAML and `config set` coerce an all-digit value (e.g. a numeric
/// password) to `int`, so numbers count too. Bools never mask.
///
/// PARITY: `_maskable_secret_text`.
pub fn maskable_secret_text(value: &Value) -> String {
    match value {
        Value::Bool(_) => String::new(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        _ => String::new(),
    }
}

/// Bound for `redact_config_value` recursion (pathological/cyclic
/// configs).
///
/// PARITY: the `_depth > 20` guard.
pub const MAX_REDACT_DEPTH: usize = 20;

/// Copy of *value* with credential-shaped keys masked.
///
/// PARITY: `redact_config_value` — a secret key's maskable scalar is
/// `mask_secret`ed unless it is an `${ENV}` placeholder; everything
/// else recurses structurally; past the depth bound the value passes
/// through untouched.
pub fn redact_config_value(value: &Value) -> Value {
    redact_at(value, 0)
}

fn redact_at(value: &Value, depth: usize) -> Value {
    if depth > MAX_REDACT_DEPTH {
        return value.clone();
    }
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, item) in map {
                let text = maskable_secret_text(item);
                let masked = is_secret_config_key(key)
                    && !text.is_empty()
                    && !is_env_placeholder(&text);
                if masked {
                    out.insert(key.clone(), Value::String(mask_secret(&text)));
                } else {
                    out.insert(key.clone(), redact_at(item, depth + 1));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| redact_at(item, depth + 1)).collect())
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn secret_key_table_matches_upstream_rules() {
        assert!(is_secret_config_key("model.api_key"));
        assert!(is_secret_config_key("headers.X-API-Key"));
        assert!(is_secret_config_key("a.client_secret"));
        assert!(is_secret_config_key("a.bearer"));
        assert!(!is_secret_config_key("token_count"));
        assert!(!is_secret_config_key("secret_santa"));
        assert!(!is_secret_config_key("mcp_servers.s.auth"));
        assert!(!is_secret_config_key("model.base_url"));
        // .env-routed names: secret unless a non-secret suffix.
        assert!(is_secret_config_key("GITHUB_TOKEN"));
        assert!(!is_secret_config_key("TERMINAL_SSH_HOST"));
        assert!(!is_secret_config_key("TOOL_GATEWAY_URL"));
    }

    #[test]
    fn env_placeholder_only_whole_value() {
        assert!(is_env_placeholder("${OPENAI_API_KEY}"));
        assert!(!is_env_placeholder("${9BAD}"));
        assert!(!is_env_placeholder("prefix-${KEY}"));
        assert!(!is_env_placeholder("${KEY}suffix"));
        assert!(!is_env_placeholder("$KEY"));
    }

    #[test]
    fn mask_secret_shapes() {
        assert_eq!(mask_secret(""), "");
        assert_eq!(mask_secret("short"), "***");
        assert_eq!(mask_secret("sk-proj-1234567890abcd"), "sk-p...abcd");
        // Control bytes strip before measuring.
        assert_eq!(mask_secret("\u{1}ab"), "***");
        assert_eq!(mask_secret("123456789012"), "1234...9012");
    }

    #[test]
    fn maskable_text_rules() {
        assert_eq!(maskable_secret_text(&json!(1234)), "1234");
        assert_eq!(maskable_secret_text(&json!(1.5)), "1.5");
        assert_eq!(maskable_secret_text(&json!(true)), "");
        assert_eq!(maskable_secret_text(&json!({"a": 1})), "");
        assert_eq!(maskable_secret_text(&json!("x")), "x");
    }

    #[test]
    fn redact_masks_structurally_and_spares_placeholders_and_bools() {
        let input = json!({
            "model": {"api_key": "sk-proj-1234567890abcd", "provider": "p"},
            "key_env": "${MY_SECRET}",
            "password": 123456789012,
            "enabled": true,
            "nested": {"token": "abc"},
            "list": [{"secret": "supersecretvalue"}],
            "auth": "oauth",
        });
        let out = redact_config_value(&input);
        assert_eq!(out["model"]["api_key"], json!("sk-p...abcd"));
        assert_eq!(out["model"]["provider"], json!("p"));
        // key_env is a pointer name under a secret key, but its value is
        // an env placeholder -> printed as-is.
        assert_eq!(out["key_env"], json!("${MY_SECRET}"));
        // Numeric password coerced by YAML still masks (12 digits -> head/tail).
        assert_eq!(out["password"], json!("1234...9012"));
        assert_eq!(out["enabled"], json!(true));
        assert_eq!(out["nested"]["token"], json!("***"));
        assert_eq!(out["list"][0]["secret"], json!("supe...alue"));
        assert_eq!(out["auth"], json!("oauth"));
    }

    #[test]
    fn redact_depth_bound_passes_through() {
        let mut deep = json!("leaf-secret-value");
        for _ in 0..30 {
            deep = json!({"api_key": deep});
        }
        let out = redact_config_value(&deep);
        // Outer levels mask; the walk stops recursing past the bound
        // instead of overflowing — the result is still structurally a
        // value, never a crash.
        assert!(out.is_object());
    }
}
