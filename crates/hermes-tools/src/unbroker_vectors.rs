//! Search-vector expansion for the unbroker skill, ported from
//! `optional-skills/security/unbroker/scripts/vectors.py` @ a6d60ed (53 LOC).
//!
//! Chosen Rust module name: `unbroker_vectors` (leaf `vectors` is too generic
//! for `crates/hermes-tools`; follows the sibling `unbroker_scan` convention).
//!
//! Upstream contract:
//! - `supported_by(broker)` reads `broker["search"]["by"]`, default
//!   `["name"]` when missing, null, or empty.
//! - `search_vectors(dossier, broker)` emits one `{by, query}` entry per
//!   identifier the broker supports: every name x every location, then one
//!   per phone, one per email, and one per address that has a `line1`.
//!
//! The `all_names` / `all_addresses` / `all_locations` helpers are vendored
//! from `scripts/dossier.py` (same pin) so this module stays self-contained;
//! no `dossier` crate exists in this workspace yet.
//!
//! DOCUMENTED DIVERGENCES:
//! - `all_addresses` keeps only `line1`/`city`/`state`/`postal`/`kind`;
//!   upstream preserves every extra address key. `search_vectors` reads only
//!   those four keys, so emitted vectors are identical.
//! - A non-array `by` falls back to the default (upstream would split a
//!   string into chars; no broker record does this). Non-string identifiers
//!   are skipped.

use std::collections::HashSet;

use serde_json::Value;

/// Default `search.by` when a broker record declares none.
pub const DEFAULT_SEARCH_BY: &str = "name";

/// Distinct city/state pair across all dossier addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub city: String,
    pub state: Option<String>,
}

/// Current or prior address, tagged with `kind` (`current`|`prior`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub line1: Option<String>,
    pub city: Option<String>,
    pub state: Option<String>,
    pub postal: Option<String>,
    pub kind: String,
}

/// One concrete `{by, query}` search to run on a broker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchVector {
    pub by: String,
    pub query: Value,
}

fn str_field(obj: &Value, key: &str) -> Option<String> {
    obj.get(key)
        .and_then(Value::as_str)
        .map(|s| s.to_string())
}

/// What a broker can be searched by; default if the record declares none.
pub fn supported_by(broker: &Value) -> Vec<String> {
    if let Some(Value::Array(items)) = broker.get("search").and_then(|s| s.get("by")) {
        let out: Vec<String> = items
            .iter()
            .filter_map(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .collect();
        if !out.is_empty() {
            return out;
        }
    }
    vec![DEFAULT_SEARCH_BY.to_string()]
}

/// Primary name + aliases, deduped case-insensitively, in priority order.
pub fn all_names(dossier: &Value) -> Vec<String> {
    let missing = Value::Null;
    let ident = dossier.get("identity").unwrap_or(&missing);
    let mut candidates: Vec<&str> = Vec::new();
    if let Some(name) = ident.get("full_name").and_then(Value::as_str) {
        candidates.push(name);
    }
    if let Some(Value::Array(aliases)) = ident.get("also_known_as") {
        for alias in aliases.iter().filter_map(Value::as_str) {
            candidates.push(alias);
        }
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for name in candidates {
        if name.is_empty() {
            continue;
        }
        if seen.insert(name.to_lowercase()) {
            out.push(name.to_string());
        }
    }
    out
}

/// Current + prior addresses, each tagged with `kind`.
pub fn all_addresses(dossier: &Value) -> Vec<Address> {
    let missing = Value::Null;
    let ident = dossier.get("identity").unwrap_or(&missing);
    let mut out = Vec::new();
    if let Some(cur) = ident.get("current_address") {
        if cur.is_object() {
            out.push(Address {
                line1: str_field(cur, "line1"),
                city: str_field(cur, "city"),
                state: str_field(cur, "state"),
                postal: str_field(cur, "postal"),
                kind: str_field(cur, "kind").unwrap_or_else(|| "current".to_string()),
            });
        }
    }
    if let Some(Value::Array(priors)) = ident.get("prior_addresses") {
        for addr in priors.iter().filter(|a| a.is_object()) {
            out.push(Address {
                line1: str_field(addr, "line1"),
                city: str_field(addr, "city"),
                state: str_field(addr, "state"),
                postal: str_field(addr, "postal"),
                kind: str_field(addr, "kind").unwrap_or_else(|| "prior".to_string()),
            });
        }
    }
    out
}

/// Distinct city/state pairs across all addresses (current first, deduped).
pub fn all_locations(dossier: &Value) -> Vec<Location> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for addr in all_addresses(dossier) {
        let city = match addr.city {
            Some(c) if !c.is_empty() => c,
            _ => continue,
        };
        let key = (
            city.to_lowercase(),
            addr.state.as_deref().unwrap_or("").to_lowercase(),
        );
        if seen.insert(key) {
            out.push(Location {
                city,
                state: addr.state,
            });
        }
    }
    out
}

fn opt_string(value: Option<String>) -> Value {
    value.map(Value::String).unwrap_or(Value::Null)
}

/// List of `{by, query}` searches to run for this subject on this broker.
pub fn search_vectors(dossier: &Value, broker: &Value) -> Vec<SearchVector> {
    let by = supported_by(broker);
    let supports = |channel: &str| by.iter().any(|b| b.as_str() == channel);
    let mut vectors = Vec::new();

    if supports("name") {
        let names = all_names(dossier);
        let locations = all_locations(dossier);
        if locations.is_empty() {
            for name in &names {
                vectors.push(SearchVector {
                    by: "name".to_string(),
                    query: Value::Object(
                        [("full_name".to_string(), Value::String(name.clone()))]
                            .into_iter()
                            .collect(),
                    ),
                });
            }
        } else {
            for name in &names {
                for loc in &locations {
                    vectors.push(SearchVector {
                        by: "name".to_string(),
                        query: Value::Object(
                            [
                                ("full_name".to_string(), Value::String(name.clone())),
                                ("city".to_string(), Value::String(loc.city.clone())),
                                ("state".to_string(), opt_string(loc.state.clone())),
                            ]
                            .into_iter()
                            .collect(),
                        ),
                    });
                }
            }
        }
    }

    if supports("phone") {
        if let Some(Value::Array(phones)) = dossier
            .get("identity")
            .and_then(|ident| ident.get("phones"))
        {
            for phone in phones.iter().filter_map(Value::as_str) {
                vectors.push(SearchVector {
                    by: "phone".to_string(),
                    query: Value::Object(
                        [("phone".to_string(), Value::String(phone.to_string()))]
                            .into_iter()
                            .collect(),
                    ),
                });
            }
        }
    }

    if supports("email") {
        if let Some(Value::Array(emails)) = dossier
            .get("identity")
            .and_then(|ident| ident.get("emails"))
        {
            for email in emails.iter().filter_map(Value::as_str) {
                vectors.push(SearchVector {
                    by: "email".to_string(),
                    query: Value::Object(
                        [("email".to_string(), Value::String(email.to_string()))]
                            .into_iter()
                            .collect(),
                    ),
                });
            }
        }
    }

    if supports("address") {
        for addr in all_addresses(dossier) {
            match &addr.line1 {
                Some(line1) if !line1.is_empty() => {}
                _ => continue,
            }
            vectors.push(SearchVector {
                by: "address".to_string(),
                query: Value::Object(
                    [
                        ("line1".to_string(), opt_string(addr.line1.clone())),
                        ("city".to_string(), opt_string(addr.city.clone())),
                        ("state".to_string(), opt_string(addr.state.clone())),
                        ("postal".to_string(), opt_string(addr.postal.clone())),
                    ]
                    .into_iter()
                    .collect(),
                ),
            });
        }
    }

    vectors
}
