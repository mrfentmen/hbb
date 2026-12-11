//! Slack `config.extra`-else-env readers (upstream
//! `plugins/platforms/slack/adapter_config_readers.py` @ a6d60ed).
//!
//! The upstream module holds two method factories. Each binds a config key,
//! an env var, and one option, then returns a getter named `_slack_<key>` that
//! delegates to the adapter's reader. Rust has no bound-method factory here,
//! so the bound parameters live in `FlagGetter` / `ChannelSetGetter` and
//! `read` is the getter call. The readers mirror
//! `SlackAdapter._extra_or_env_flag` / `_extra_or_env_channel_set` (adapter.py)
//! and `extra_or_secret` (gateway/platforms/_shared.py): an explicit scoped
//! env value wins, then `config.extra[key]` (a blank YAML value is kept), then
//! the default.

use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// Scoped secret source — upstream `get_scoped_secret`.
pub trait SecretScope {
    fn secret(&self, env_var: &str) -> Option<String>;
}

/// Process environment, for single-profile and default-profile installs.
pub struct ProcessSecretScope;

impl SecretScope for ProcessSecretScope {
    fn secret(&self, env_var: &str) -> Option<String> {
        std::env::var(env_var).ok()
    }
}

fn extra_or_secret(
    extra: &Map<String, Value>,
    key: &str,
    env_var: &str,
    scope: &dyn SecretScope,
    default: Value,
) -> Value {
    if let Some(value) = scope.secret(env_var) {
        if !value.trim().is_empty() {
            return Value::String(value);
        }
    }
    match extra.get(key) {
        Some(Value::Null) | None => default,
        Some(value) => value.clone(),
    }
}

fn flag_value(configured: &Value, strip: bool) -> bool {
    match configured {
        Value::String(s) => {
            let s = if strip { s.trim() } else { s.as_str() };
            matches!(s.to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on")
        }
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
        Value::Null => false,
    }
}

/// Python's `str()` for the scalar shapes a YAML channel id can take.
fn py_str(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(b) => (if *b { "True" } else { "False" }).to_string(),
        Value::Null => "None".to_string(),
        other => other.to_string(),
    }
}

fn channel_set(raw: Value, coerce_scalar: bool) -> BTreeSet<String> {
    if let Value::Array(items) = raw {
        return items
            .iter()
            .map(|item| py_str(item).trim().to_string())
            .filter(|item| !item.is_empty())
            .collect();
    }
    let text = match raw {
        Value::String(s) => s,
        other if coerce_scalar => py_str(&other).trim().to_string(),
        _ => return BTreeSet::new(),
    };
    if text.trim().is_empty() {
        return BTreeSet::new();
    }
    text.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

/// Bound `_extra_or_env_flag_getter(...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlagGetter {
    pub key: &'static str,
    pub env_var: &'static str,
    pub strip: bool,
}

impl FlagGetter {
    /// Upstream `getter.__name__`.
    pub fn name(&self) -> String {
        format!("_slack_{}", self.key)
    }

    /// Upstream `getter(self)`.
    pub fn read(&self, extra: &Map<String, Value>, scope: &dyn SecretScope) -> bool {
        flag_value(
            &extra_or_secret(extra, self.key, self.env_var, scope, Value::Bool(false)),
            self.strip,
        )
    }
}

/// Bind an opt-in flag reader: `config.extra[key]` else `env_var`, default off.
pub const fn extra_or_env_flag_getter(
    key: &'static str,
    env_var: &'static str,
    strip: bool,
) -> FlagGetter {
    FlagGetter {
        key,
        env_var,
        strip,
    }
}

/// Bound `_extra_or_env_channel_set_getter(...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelSetGetter {
    pub key: &'static str,
    pub env_var: &'static str,
    pub coerce_scalar: bool,
}

impl ChannelSetGetter {
    /// Upstream `getter.__name__`.
    pub fn name(&self) -> String {
        format!("_slack_{}", self.key)
    }

    /// Upstream `getter(self)`.
    pub fn read(
        &self,
        extra: &Map<String, Value>,
        scope: &dyn SecretScope,
    ) -> BTreeSet<String> {
        channel_set(
            extra_or_secret(extra, self.key, self.env_var, scope, Value::String(String::new())),
            self.coerce_scalar,
        )
    }
}

/// Bind a channel-id set reader: `config.extra[key]` (list or CSV) else `env_var` CSV.
pub const fn extra_or_env_channel_set_getter(
    key: &'static str,
    env_var: &'static str,
    coerce_scalar: bool,
) -> ChannelSetGetter {
    ChannelSetGetter {
        key,
        env_var,
        coerce_scalar,
    }
}
