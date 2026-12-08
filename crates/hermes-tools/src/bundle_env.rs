//! Non-secret environment defaults and explicit clears carried by a desktop bundle.
//!
//! PARITY: `scripts/releases/bundle_env.py` @ a6d60ed (42 LOC, ported 1:1).
//!
//! Upstream keeps `_ALLOWED` aligned with the Desktop bundle banner and the
//! channel decoder. `validate` accepts only those names with `str | None`
//! values containing no NUL; `parse_assignments` builds that mapping from
//! `--bundle-env NAME=VALUE` flags plus `--bundle-unset` names; `decode`
//! parses the `BUNDLE_ENV_JSON` workflow input (`""` means `{}`).
//!
//! DIVERGENCE (documented, invisible to equality): Python dicts preserve
//! insertion order; this port returns a `BTreeMap` (sorted by key). Dict
//! equality upstream is order-independent, and the only consumer that
//! serializes (`channel_build.dispatch_command`) uses `sort_keys=True`.

use std::collections::BTreeMap;

use serde_json::Value;

/// Names a desktop bundle may carry. Keep aligned with the Desktop bundle
/// banner and the channel decoder (upstream `_ALLOWED`).
pub const ALLOWED_NAMES: &[&str] = &[
    "HERMES_HOME",
    "HERMES_DATA_DIR_SUFFIX",
    "HERMES_DESKTOP_USER_DATA_DIR",
    "HERMES_SHARED_AUTH_DIR",
    "HERMES_PREVIEW_FULL_CONNECTORS",
];

/// True when `name` is one of [`ALLOWED_NAMES`].
pub fn is_allowed(name: &str) -> bool {
    ALLOWED_NAMES.contains(&name)
}

/// Validated bundle environment: allowed name to value (`None` = explicit clear).
pub type BundleEnv = BTreeMap<String, Option<String>>;

/// Typed mirror of upstream `ValueError` cases plus JSON parse failures.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BundleEnvError {
    /// Input JSON value is not an object.
    #[error("Bundle environment must be a JSON object")]
    NotAnObject,
    /// Name is not in [`ALLOWED_NAMES`].
    #[error("Bundle environment name is not permitted: {0}")]
    NameNotPermitted(String),
    /// Value is neither `None` nor a NUL-free string.
    #[error("Bundle environment value for {0} must be a string without NUL or null")]
    BadValue(String),
    /// A `--bundle-env` assignment has no `=`.
    #[error("--bundle-env requires NAME=VALUE")]
    MissingEquals,
    /// Same name appears twice across assignments/unset.
    #[error("Duplicate bundle environment name: {0}")]
    Duplicate(String),
    /// `decode` input is not valid JSON.
    #[error("invalid bundle environment JSON: {0}")]
    InvalidJson(String),
}

fn check_entries(entries: BTreeMap<String, Option<String>>) -> Result<BundleEnv, BundleEnvError> {
    for (key, value) in &entries {
        if !is_allowed(key) {
            return Err(BundleEnvError::NameNotPermitted(key.clone()));
        }
        if let Some(text) = value {
            if text.contains('\0') {
                return Err(BundleEnvError::BadValue(key.clone()));
            }
        }
    }
    Ok(entries)
}

/// Validate an already-parsed JSON value into a [`BundleEnv`].
///
/// Mirrors upstream `validate`: non-objects and non-`str`-`None` values fail.
pub fn validate(values: &Value) -> Result<BundleEnv, BundleEnvError> {
    let object = values.as_object().ok_or(BundleEnvError::NotAnObject)?;
    let mut out = BTreeMap::new();
    for (key, value) in object {
        if !is_allowed(key) {
            return Err(BundleEnvError::NameNotPermitted(key.clone()));
        }
        match value {
            Value::Null => {
                out.insert(key.clone(), None);
            }
            Value::String(text) => {
                if text.contains('\0') {
                    return Err(BundleEnvError::BadValue(key.clone()));
                }
                out.insert(key.clone(), Some(text.clone()));
            }
            _ => return Err(BundleEnvError::BadValue(key.clone())),
        }
    }
    Ok(out)
}

/// Build a [`BundleEnv`] from `--bundle-env NAME=VALUE` assignments and
/// `--bundle-unset` names. Duplicates across either list fail.
pub fn parse_assignments<A: AsRef<str>, U: AsRef<str>>(
    assignments: &[A],
    unset: &[U],
) -> Result<BundleEnv, BundleEnvError> {
    let mut entries: BTreeMap<String, Option<String>> = BTreeMap::new();
    for assignment in assignments {
        let assignment = assignment.as_ref();
        let Some((key, value)) = assignment.split_once('=') else {
            return Err(BundleEnvError::MissingEquals);
        };
        if entries.contains_key(key) {
            return Err(BundleEnvError::Duplicate(key.to_string()));
        }
        entries.insert(key.to_string(), Some(value.to_string()));
    }
    for name in unset {
        let name = name.as_ref();
        if entries.contains_key(name) {
            return Err(BundleEnvError::Duplicate(name.to_string()));
        }
        entries.insert(name.to_string(), None);
    }
    check_entries(entries)
}

/// Parse the `BUNDLE_ENV_JSON` workflow input. Empty string means `{}`.
pub fn decode(raw: &str) -> Result<BundleEnv, BundleEnvError> {
    let text = if raw.is_empty() { "{}" } else { raw };
    let value: Value =
        serde_json::from_str(text).map_err(|err| BundleEnvError::InvalidJson(err.to_string()))?;
    validate(&value)
}
