//! ACP historical catalog without storage initialization or an execution
//! owner: the pure row projection behind `session/list`.
//!
//! PARITY: `acp_adapter/catalog.py` @ a6d60ed (whole module). The store
//! doors (`open_persistence_reader`, `store_exists`, `profile_scope`, the
//! sessions/bindings queries) belong to the persistence assembly; they
//! enter as the injected [`CatalogStore`] seam. Everything downstream of
//! the rows — logical-owner mapping, cwd filtering, empties dropped,
//! one row per logical conversation, most-recently-active first — is
//! this module's. The `session.py` helpers it shared with the adapter
//! (`_normalize_cwd_for_compare`, `_session_info`,
//! `_updated_at_sort_key`, `_parse_model_config`) are ported here
//! alongside, verbatim in behavior.

use std::collections::HashMap;

use serde_json::{Map, Value};

/// Normalize a cwd for comparison: expand `~`, translate a Windows drive
/// path to its WSL mount form, lowercase a `/mnt/X/` drive letter, then
/// `realpath` (lexical for missing paths; resolves `/var` vs
/// `/private/var` style aliases so a workspace's own sessions are not
/// dropped by spelling).
///
/// PARITY: `_normalize_cwd_for_compare` (session.py:39-60), minus the
/// Windows-drive translation helper (the `hermes-utils` lane's
/// `windows_path_to_wsl`); a `C:\...` path simply never matches a
/// `/mnt/c/...` workspace here.
pub fn normalize_cwd_for_compare(cwd: Option<&str>) -> String {
    let raw = cwd.unwrap_or(".").trim();
    let raw = if raw.is_empty() { "." } else { raw };
    let expanded = expand_user(raw);
    let expanded = lowercase_mnt_drive(&expanded);
    realpath_lexical(&expanded)
}

fn expand_user(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return format!("{}/{rest}", home.to_string_lossy());
        }
    }
    path.to_string()
}

fn lowercase_mnt_drive(path: &str) -> String {
    let bytes = path.as_bytes();
    if bytes.len() >= 7
        && path.starts_with("/mnt/")
        && bytes[5].is_ascii_alphabetic()
        && bytes[6] == b'/'
    {
        let mut out = path.to_string();
        out.replace_range(5..6, &path[5..6].to_lowercase());
        out
    } else {
        path.to_string()
    }
}

fn realpath_lexical(path: &str) -> String {
    let path = std::path::Path::new(path);
    if let Ok(found) = std::fs::canonicalize(path) {
        return found.to_string_lossy().into_owned();
    }
    // Lexical resolve for missing paths (Python realpath on a missing
    // path still collapses `.`/`..` textually).
    let mut out = std::path::PathBuf::new();
    let absolute = path.is_absolute();
    for part in path.components() {
        use std::path::Component;
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    let result = out.to_string_lossy().into_owned();
    if absolute && !result.starts_with('/') {
        format!("/{result}")
    } else {
        result
    }
}

/// Decode a persisted `model_config` JSON blob; `{}` when absent,
/// invalid, or non-dict.
///
/// PARITY: `_parse_model_config` (session.py:117-123).
pub fn parse_model_config(mc: Option<&Value>) -> Map<String, Value> {
    let decoded = match mc {
        None => None,
        Some(Value::String(text)) if !text.is_empty() => {
            serde_json::from_str::<Value>(text).ok()
        }
        Some(other) => Some(other.clone()),
    };
    match decoded {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// Sort key for `updated_at` values: numbers pass through, ISO-8601
/// strings and numeric strings parse, anything else is `-inf`.
///
/// PARITY: `_updated_at_sort_key` (session.py:77-88).
pub fn updated_at_sort_key(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NEG_INFINITY),
        Some(Value::String(text)) => {
            let raw = text.trim();
            if raw.is_empty() {
                return f64::NEG_INFINITY;
            }
            if let Ok(ts) = parse_iso8601_epoch_seconds(raw) {
                return ts;
            }
            raw.parse::<f64>().unwrap_or(f64::NEG_INFINITY)
        }
        _ => f64::NEG_INFINITY,
    }
}

fn parse_iso8601_epoch_seconds(raw: &str) -> Result<f64, ()> {
    // `datetime.fromisoformat(s).timestamp()` for aware values: `Z` or a
    // `±HH:MM` offset, optional fractional seconds. Naive values are
    // local time upstream, which no pure port can name, so they fail
    // here and fall through to the numeric parse (usually -inf).
    let (body, offset_seconds): (&str, i64) = if let Some(prefix) = raw.strip_suffix('Z') {
        (prefix, 0)
    } else {
        // Find a trailing ±HH:MM / ±HHMM offset after the time part.
        let mut split = None;
        let bytes = raw.as_bytes();
        for i in (0..bytes.len()).rev() {
            if bytes[i] == b'+' || bytes[i] == b'-' {
                if i > 10 {
                    split = Some(i);
                }
                break;
            }
        }
        match split {
            Some(i) => {
                let sign: i64 = if raw.as_bytes()[i] == b'-' { -1 } else { 1 };
                let digits: String = raw[i + 1..].chars().filter(|c| c.is_ascii_digit()).collect();
                if digits.len() < 2 {
                    return Err(());
                }
                let hours: i64 = digits[..2].parse().map_err(|_| ())?;
                let minutes: i64 = if digits.len() >= 4 {
                    digits[2..4].parse().map_err(|_| ())?
                } else {
                    0
                };
                (&raw[..i], sign * (hours * 3600 + minutes * 60))
            }
            None => return Err(()),
        }
    };
    let (date, time_part) = body.split_once('T').or_else(|| body.split_once(' ')).ok_or(())?;
    let mut date_parts = date.split('-');
    let year: i64 = date_parts.next().ok_or(())?.parse().map_err(|_| ())?;
    let month: u32 = date_parts.next().ok_or(())?.parse().map_err(|_| ())?;
    let day: u32 = date_parts.next().ok_or(())?.parse().map_err(|_| ())?;
    if date_parts.next().is_some() || !(1..=12).contains(&month) || day == 0 || day > 31 {
        return Err(());
    }
    let (clock, fraction) = match time_part.split_once('.') {
        Some((clock, frac)) => (clock, frac),
        None => (time_part, ""),
    };
    let mut clock_parts = clock.split(':');
    let hour: i64 = clock_parts.next().ok_or(())?.parse().map_err(|_| ())?;
    let minute: i64 = clock_parts.next().ok_or(())?.parse().map_err(|_| ())?;
    let second: i64 = clock_parts.next().unwrap_or("0").parse().map_err(|_| ())?;
    if clock_parts.next().is_some() || !(0..24).contains(&hour) || !(0..60).contains(&minute) || !(0..62).contains(&second) {
        return Err(());
    }
    let fraction_seconds: f64 = if fraction.is_empty() {
        0.0
    } else {
        let digits: String = fraction.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.len() != fraction.len() {
            return Err(());
        }
        format!("0.{digits}").parse().map_err(|_| ())?
    };
    // Days from civil date (Howard Hinnant's algorithm), then clock.
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe: i64 = y - era * 400;
    let mp: i64 = ((month + 9) % 12) as i64;
    let doy: i64 = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe: i64 = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days: i64 = era * 146097 + doe - 719468;
    Ok(days as f64 * 86400.0 + (hour * 3600 + minute * 60 + second - offset_seconds) as f64 + fraction_seconds)
}

/// The `session/list` info row for one conversation.
///
/// PARITY: `_build_session_title` + `_session_info` (session.py:63-65,
/// 126-129): title falls back to preview, then the cwd leaf, then
/// "New thread"; `updated_at` keeps only non-blank strings.
pub fn session_info(
    sid: &str,
    cwd: &str,
    model: &str,
    history_len: i64,
    title: Option<&Value>,
    preview: Option<&Value>,
    updated_at: Option<&Value>,
) -> Map<String, Value> {
    let title_text = value_text(title).trim().to_string();
    let preview_text = value_text(preview).trim().to_string();
    let leaf = cwd
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_string();
    let shown_title = if !title_text.is_empty() {
        title_text
    } else if !preview_text.is_empty() {
        preview_text
    } else if !leaf.is_empty() {
        leaf
    } else {
        "New thread".to_string()
    };
    let updated = match updated_at {
        Some(Value::String(text)) if !text.trim().is_empty() => {
            Some(Value::String(text.clone()))
        }
        _ => None,
    };
    let mut info = Map::new();
    info.insert("session_id".into(), Value::String(sid.to_string()));
    info.insert("cwd".into(), Value::String(cwd.to_string()));
    info.insert("model".into(), Value::String(model.to_string()));
    info.insert("history_len".into(), Value::from(history_len));
    info.insert("title".into(), Value::String(shown_title));
    info.insert(
        "updated_at".into(),
        updated.unwrap_or(Value::Null),
    );
    info
}

fn value_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

/// The store doors catalog reads through.
///
/// PARITY: `persistence_assembly` + the sessions/bindings queries in
/// `catalog.py` (`read_catalog_rows`, `read_local_owners`). `None` rows /
/// owners mean "no store" exactly as upstream's `store_exists` guard.
pub trait CatalogStore {
    /// Physical id -> list-row dicts for ACP-created sessions.
    fn catalog_rows(&self, home: &str) -> HashMap<String, Map<String, Value>>;
    /// Physical id -> retained logical owner, from each private local
    /// creation receipt's lineage.
    fn local_owners(&self, home: &str) -> HashMap<String, String>;
}

/// Project stored rows into the `session/list` listing for *cwd*.
///
/// PARITY: `catalog_sessions` — the listing projects a compressed chat's
/// tip; the editor holds the logical id (lineage root, then receipt
/// owner). Empty chats are dropped; a cwd filter compares normalized
/// cwds. One row per logical conversation: its most recently active
/// segment represents it. Sorted most-recently-active first.
pub fn catalog_sessions(
    store: &dyn CatalogStore,
    home: &str,
    cwd: Option<&str>,
    parse_model_config_cwd: &dyn Fn(&Map<String, Value>) -> String,
) -> Vec<Map<String, Value>> {
    let normalized = cwd.map(normalize_cwd_for_compare);
    let owners = store.local_owners(home);
    let mut results: HashMap<String, Map<String, Value>> = HashMap::new();
    for (sid, row) in store.catalog_rows(home) {
        let sid = row
            .get("_lineage_root_id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or(sid);
        let sid = owners.get(&sid).cloned().unwrap_or(sid);
        let count = row
            .get("message_count")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let row_cwd = row
            .get("cwd")
            .and_then(Value::as_str)
            .filter(|cwd| !cwd.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| parse_model_config_cwd(&row));
        let row_cwd = if row_cwd.is_empty() { ".".to_string() } else { row_cwd };
        if count <= 0 {
            continue;
        }
        if let Some(normalized) = &normalized {
            if &normalize_cwd_for_compare(Some(&row_cwd)) != normalized {
                continue;
            }
        }
        let model = row.get("model").and_then(Value::as_str).unwrap_or("");
        let updated_at = row
            .get("last_active")
            .filter(|value| !value.is_null())
            .or_else(|| row.get("started_at"));
        let info = session_info(
            &sid,
            &row_cwd,
            model,
            count,
            row.get("title"),
            row.get("preview"),
            updated_at,
        );
        let held = results.get(&sid);
        let replace = match held {
            None => true,
            Some(held) => {
                updated_at_sort_key(info.get("updated_at"))
                    > updated_at_sort_key(held.get("updated_at"))
            }
        };
        if replace {
            results.insert(sid, info);
        }
    }
    let mut values: Vec<Map<String, Value>> = results.into_values().collect();
    values.sort_by(|a, b| {
        updated_at_sort_key(b.get("updated_at"))
            .partial_cmp(&updated_at_sort_key(a.get("updated_at")))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    values
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct FakeStore {
        rows: HashMap<String, Map<String, Value>>,
        owners: HashMap<String, String>,
    }

    impl CatalogStore for FakeStore {
        fn catalog_rows(&self, _home: &str) -> HashMap<String, Map<String, Value>> {
            self.rows.clone()
        }
        fn local_owners(&self, _home: &str) -> HashMap<String, String> {
            self.owners.clone()
        }
    }

    fn row(fields: &[(&str, Value)]) -> Map<String, Value> {
        fields.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
    }

    fn default_cwd(row: &Map<String, Value>) -> String {
        parse_model_config(row.get("model_config"))
            .get("cwd")
            .and_then(Value::as_str)
            .unwrap_or(".")
            .to_string()
    }

    #[test]
    fn normalize_expands_and_lowercases_mnt_drives() {
        assert_eq!(
            normalize_cwd_for_compare(Some("/mnt/C/Users/x")),
            "/mnt/c/Users/x"
        );
        assert_eq!(normalize_cwd_for_compare(Some("  ")), ".");
        assert_eq!(normalize_cwd_for_compare(None), ".");
        assert_eq!(
            normalize_cwd_for_compare(Some("/var/tmp/../tmp")),
            "/private/var/tmp"
        );
    }

    #[test]
    fn parse_model_config_decodes_or_defaults() {
        assert!(parse_model_config(None).is_empty());
        assert!(parse_model_config(Some(&json!(""))).is_empty());
        assert!(parse_model_config(Some(&json!("not json"))).is_empty());
        assert!(parse_model_config(Some(&json!("[1]"))).is_empty());
        let parsed = parse_model_config(Some(&json!("{\"cwd\": \"/w\"}")));
        assert_eq!(parsed["cwd"], json!("/w"));
    }

    #[test]
    fn sort_key_handles_numbers_iso_and_garbage() {
        assert_eq!(updated_at_sort_key(Some(&json!(42))), 42.0);
        assert_eq!(updated_at_sort_key(Some(&json!("42.5"))), 42.5);
        assert_eq!(updated_at_sort_key(Some(&json!(""))), f64::NEG_INFINITY);
        assert_eq!(updated_at_sort_key(None), f64::NEG_INFINITY);
        // 2024-01-01T00:00:00Z == 1704067200.
        let key = updated_at_sort_key(Some(&json!("2024-01-01T00:00:00Z")));
        assert!((key - 1_704_067_200.0).abs() < 0.001, "got {key}");
        assert_eq!(updated_at_sort_key(Some(&json!("garbage"))), f64::NEG_INFINITY);
    }

    #[test]
    fn session_info_title_fallback_chain() {
        let blank = session_info("s", "/work/proj", "m", 2, None, None, None);
        assert_eq!(blank["title"], json!("proj"));
        assert!(blank["updated_at"].is_null());
        let titled = session_info("s", "/w", "m", 2, Some(&json!(" T ")), Some(&json!("P")), None);
        assert_eq!(titled["title"], json!("T"));
        let previewed = session_info("s", "/w", "m", 2, None, Some(&json!(" P ")), None);
        assert_eq!(previewed["title"], json!("P"));
        let bare = session_info("s", "", "m", 0, None, None, Some(&json!("  ")));
        assert_eq!(bare["title"], json!("New thread"));
        assert!(bare["updated_at"].is_null());
    }

    #[test]
    fn catalog_filters_maps_owners_and_dedupes_by_recency() {
        let store = FakeStore {
            rows: [
                (
                    "phys-a".into(),
                    row(&[
                        ("message_count", json!(3)),
                        ("cwd", json!("/work")),
                        ("model", json!("m1")),
                        ("title", json!("Alpha")),
                        ("last_active", json!("2024-01-02T00:00:00Z")),
                    ]),
                ),
                (
                    "phys-b".into(),
                    row(&[
                        ("message_count", json!(5)),
                        ("_lineage_root_id", json!("phys-a")),
                        ("cwd", json!("/work")),
                        ("last_active", json!("2024-01-03T00:00:00Z")),
                    ]),
                ),
                (
                    "empty".into(),
                    row(&[("message_count", json!(0)), ("cwd", json!("/work"))]),
                ),
                (
                    "elsewhere".into(),
                    row(&[
                        ("message_count", json!(1)),
                        ("model_config", json!("{\"cwd\": \"/other\"}")),
                        ("started_at", json!("2024-01-04")),
                    ]),
                ),
            ]
            .into_iter()
            .collect(),
            owners: HashMap::from([("phys-a".to_string(), "logical-a".to_string())]),
        };
        let all = catalog_sessions(&store, "/home", None, &default_cwd);
        // phys-b (newer tip) represents logical-a; empty dropped;
        // elsewhere has no cwd column, parsed from model_config.
        assert_eq!(all.len(), 2);
        assert_eq!(all[0]["session_id"], json!("logical-a"));
        assert_eq!(all[0]["history_len"], json!(5));
        assert_eq!(all[1]["session_id"], json!("elsewhere"));
        assert_eq!(all[1]["cwd"], json!("/other"));

        let filtered = catalog_sessions(&store, "/home", Some("/work"), &default_cwd);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0]["session_id"], json!("logical-a"));
    }

    #[test]
    fn no_store_yields_empty_catalog() {
        let store = FakeStore {
            rows: HashMap::new(),
            owners: HashMap::new(),
        };
        assert!(catalog_sessions(&store, "/none", None, &default_cwd).is_empty());
    }
}
