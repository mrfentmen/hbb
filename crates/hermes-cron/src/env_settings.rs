//! `cron.env_settings` — profile-scoped reads of the `HERMES_*` tuning
//! settings cron reads from `.env` (`cron/env_settings.py:1-30`).
//!
//! A standalone process reads its own environ. Under
//! `gateway.multiplex_profiles` the tick runs in the launch profile's process,
//! whose environ holds the launch profile's `.env`: a cron setting there must
//! come from the served profile's fire-time secret scope, or, on the bare tick
//! thread (no scope installed), from that profile's `<home>/.env`. The source
//! is an explicit input so a multiplex read has no path to the launch environ.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

/// Which environment is authoritative for one setting read.
#[derive(Clone, Copy, Debug)]
pub enum CronEnvSource<'a> {
    /// Standalone: `os.getenv(name) or default`.
    Process,
    /// Fire-time scope installed for the served profile.
    SecretScope(&'a ProfileSecretScope),
    /// Bare multiplex tick thread with no scope: the served profile's `.env`.
    ProfileHome(&'a Path),
}

/// Served profile's secret mapping. `Debug` names keys only: `.env` values may
/// be secrets (RULES §8).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ProfileSecretScope {
    values: BTreeMap<String, String>,
}

impl fmt::Debug for ProfileSecretScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProfileSecretScope")
            .field("names", &self.names())
            .finish()
    }
}

impl ProfileSecretScope {
    /// The value for `name`, or `None` when the served profile does not define it.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    fn names(&self) -> Vec<&str> {
        self.values.keys().map(String::as_str).collect()
    }
}

/// `cron.env_settings::cron_env_setting` (upstream lines 23-30): an empty
/// process value falls back to `default`, an installed scope never falls back
/// to the process, and a missing profile key uses `default`.
pub fn cron_env_setting(name: &str, default: &str, source: CronEnvSource<'_>) -> String {
    match source {
        CronEnvSource::Process => std::env::var(name)
            .ok()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| default.to_string()),
        CronEnvSource::SecretScope(scope) => scope
            .get(name)
            .map(str::to_string)
            .unwrap_or_else(|| default.to_string()),
        CronEnvSource::ProfileHome(home) => build_profile_secret_scope(home)
            .get(name)
            .map(str::to_string)
            .unwrap_or_else(|| default.to_string()),
    }
}

/// Build the served profile's scope from `<home>/.env` (upstream
/// `build_profile_secret_scope`). Only profile values are copied: under
/// multiplex a launch-profile environ key is never a fallback.
pub fn build_profile_secret_scope(home: &Path) -> ProfileSecretScope {
    let mut values = BTreeMap::new();
    let Ok(bytes) = std::fs::read(home.join(".env")) else {
        return ProfileSecretScope { values };
    };
    for (key, raw) in parse_dotenv(&decode_env_bytes(&bytes)) {
        let resolved = expand_templates(&raw, &values);
        values.insert(key, resolved);
    }
    ProfileSecretScope { values }
}

/// BOM-stripped UTF-8, falling back to latin-1 as the upstream loader does.
fn decode_env_bytes(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => bytes.iter().map(|&byte| byte as char).collect(),
    }
}

/// One `KEY=VALUE` assignment per line; `export`, comments, and matching
/// quotes are peeled. Values stay uninterpolated here.
fn parse_dotenv(text: &str) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
        let Some((key, raw)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        let mut value = raw.trim();
        if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.starts_with('\'') && value.ends_with('\'')))
        {
            value = &value[1..value.len() - 1];
        }
        entries.push((key.to_string(), value.to_string()));
    }
    entries
}

/// Resolve `${VAR}` / `${VAR:-default}` against earlier lines of this
/// profile's `.env` only, never the process environ.
fn expand_templates(value: &str, resolved: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let expression = &after[..end];
        let (name, default) = match expression.split_once(":-") {
            Some((name, default)) => (name, Some(default)),
            None => (expression, None),
        };
        if let Some(found) = resolved.get(name).filter(|value| !value.is_empty()) {
            out.push_str(found);
        } else if let Some(default) = default {
            out.push_str(default);
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}
