//! Parity oracles for tools/mcp_schema_cache.py, mirroring upstream
//! tests/tools/test_mcp_schema_cache.py @ b9aa928.

use hermes_tools::mcp_schema_cache::{
    clear_cache_entry, config_fingerprint, get_cached_entry, has_cached_entry,
    tools_from_cache_entry, utility_tools_from_cache_entry, write_cache_entry,
};
use serde_json::{json, Value};
use std::path::PathBuf;

/// The hermes-home override is process-global; serialize the tests that
/// swap it so concurrent tests can't read each other's temp home.
static CACHE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn with_home(tmp: &std::path::Path, f: impl FnOnce()) {
    let _guard = CACHE_TEST_LOCK.lock().unwrap();
    let token = hermes_constants::home::set_hermes_home_override(Some(tmp));
    f();
    hermes_constants::home::reset_hermes_home_override(token);
}

#[test]
fn fingerprint_stable_for_same_config() {
    let a = config_fingerprint(&json!({"command": "npx", "args": ["-y", "@playwright/mcp"]}));
    let b = config_fingerprint(&json!({"command": "npx", "args": ["-y", "@playwright/mcp"]}));
    assert_eq!(a, b);
    // Exact upstream oracle: hashlib.sha256(json.dumps(sort_keys, separators)).hexdigest()[:16]
    assert_eq!(a, "89cffa4240677aac");
}

#[test]
fn fingerprint_changes_when_connection_config_changes() {
    let base = json!({"command": "npx", "args": ["-y", "@playwright/mcp"]});
    let more = json!({"command": "npx", "args": ["-y", "@playwright/mcp", "--headless"]});
    assert_ne!(config_fingerprint(&base), config_fingerprint(&more));
    assert_eq!(config_fingerprint(&more), "0c03f1bde639ec95");
    let uvx = json!({"command": "uvx"});
    assert_ne!(config_fingerprint(&base), config_fingerprint(&uvx));
    assert_eq!(config_fingerprint(&uvx), "b91c463307212bad");
    let filtered = json!({"command": "npx", "args": [], "tools": {"include": ["a"]}});
    assert_ne!(config_fingerprint(&base), config_fingerprint(&filtered));
    assert_eq!(config_fingerprint(&filtered), "70f014fd8912da92");
}

#[test]
fn fingerprint_ignores_non_connection_keys() {
    let base = json!({"command": "npx", "args": []});
    let extra = json!({"command": "npx", "args": [], "timeout": 5, "enabled": true, "lazy": true});
    assert_eq!(config_fingerprint(&base), config_fingerprint(&extra));
    assert_eq!(config_fingerprint(&base), "0faa40d7c571704d");
}

#[test]
fn fingerprint_unicode_url_matches_upstream_dumps_escaping() {
    let a = config_fingerprint(&json!({"url": "https://exämple.com/δ", "transport": "http"}));
    assert_eq!(a, "f0c434d45f89a511");
    let b = config_fingerprint(
        &json!({"url": "https://exämple.com/δ", "transport": "http", "lazy": true}),
    );
    assert_eq!(a, b);
}

/// Per-test scratch home (unique so parallel tests never share a cache file,
/// even if a future harness change drops the serialization lock).
fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "hermes_mcp_cache_test_{}_{name}",
        std::process::id()
    ))
}

#[test]
fn write_then_read_with_matching_fingerprint() {
    let tmp = temp("write_then_read_with_matching_fingerprint");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let tools =
            vec![json!({"name": "t1", "description": "d", "inputSchema": {"type": "object"}})];
        write_cache_entry("srv", "fp1", tools.clone(), Some(vec![]));
        let entry = get_cached_entry("srv", "fp1");
        assert!(entry.is_some());
        assert_eq!(tools_from_cache_entry(&entry.unwrap()), tools);
        let entry = get_cached_entry("srv", "fp1").unwrap();
        assert_eq!(utility_tools_from_cache_entry(&entry), Vec::<Value>::new());
        assert!(has_cached_entry("srv", "fp1"));
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn fingerprint_mismatch_returns_none() {
    let tmp = temp("fingerprint_mismatch_returns_none");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        write_cache_entry("srv", "fp1", vec![], Some(vec![]));
        assert!(get_cached_entry("srv", "OTHER").is_none());
        assert!(!has_cached_entry("srv", "OTHER"));
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn missing_server_returns_none() {
    let tmp = temp("missing_server_returns_none");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        assert!(get_cached_entry("nope", "fp").is_none());
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn clear_cache_entry_test() {
    let tmp = temp("clear_cache_entry_test");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        write_cache_entry("srv", "fp1", vec![], Some(vec![]));
        clear_cache_entry("srv");
        assert!(get_cached_entry("srv", "fp1").is_none());
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn corrupt_cache_file_is_tolerated() {
    let tmp = temp("corrupt_cache_file_is_tolerated");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let dir = tmp.join("cache");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mcp_schema_cache.json"), "{not json").unwrap();
        assert!(get_cached_entry("srv", "fp").is_none());
        write_cache_entry("srv", "fp", vec![], Some(vec![]));
        assert!(has_cached_entry("srv", "fp"));
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn malformed_entry_shapes_are_tolerated() {
    assert_eq!(
        tools_from_cache_entry(&json!({"tools": "nope"})),
        Vec::<Value>::new()
    );
    assert_eq!(
        utility_tools_from_cache_entry(&json!({})),
        Vec::<Value>::new()
    );
}

#[test]
fn cache_lives_under_hermes_home_cache_dir_with_0600() {
    let tmp = temp("cache_lives_under_hermes_home_cache_dir_with_0600");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        // Path is private; write then check the canonical location + mode.
        write_cache_entry("srv", "fp", vec![], Some(vec![]));
        let path = tmp.join("cache").join("mcp_schema_cache.json");
        assert!(path.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "cache file must be user-only (0o600)");
        }
        let entry = get_cached_entry("srv", "fp");
        assert!(entry.is_some());
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn identical_payload_skips_rewrite() {
    let tmp = temp("identical_payload_skips_rewrite");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let tools = vec![json!({"name": "t1", "description": "d", "inputSchema": {}})];
        write_cache_entry("srv", "fp1", tools.clone(), Some(vec![]));
        let path = tmp.join("cache").join("mcp_schema_cache.json");
        let mtime1 = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        // Identical payload (reconnect / list_changed refresh) → no rewrite.
        write_cache_entry("srv", "fp1", tools.clone(), Some(vec![]));
        let mtime2 = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(
            mtime1, mtime2,
            "identical payload should not rewrite the file"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
        // Changed payload → rewrite.
        write_cache_entry("srv", "fp2", tools, Some(vec![]));
        let mtime3 = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert_ne!(mtime1, mtime3, "changed payload must rewrite the file");
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

/// PARITY @ 5d59366: TTL expiry (SEP-2549 `ttlMs` hint) — entries older
/// than their TTL miss so startup re-probes; TTL-less entries never expire.
/// Explicit-clock forms are the `time.time` seam.
#[test]
fn ttl_expiry_with_explicit_clock() {
    use hermes_tools::mcp_schema_cache::{get_cached_entry_at, write_cache_entry_at};
    let dir = temp("ttl");
    with_home(&dir, || {
        write_cache_entry_at("srv", "fp", vec![], None, Some(1000.0), None, 100.0);
        // Age 0.5s < TTL 1s → hit.
        assert!(get_cached_entry_at("srv", "fp", 100.5).is_some());
        // Age exactly TTL → miss (`>=`).
        assert!(get_cached_entry_at("srv", "fp", 101.0).is_none());
        // Age beyond → miss.
        assert!(get_cached_entry_at("srv", "fp", 200.0).is_none());
    });
}

/// TTL-less entries never expire; cache_scope persists when given.
#[test]
fn no_ttl_never_expires_and_scope_persists() {
    use hermes_tools::mcp_schema_cache::{get_cached_entry_at, write_cache_entry_at};
    let dir = temp("ttl-scope");
    with_home(&dir, || {
        write_cache_entry_at("srv", "fp", vec![], None, None, Some("user"), 0.0);
        let entry = get_cached_entry_at("srv", "fp", 999999.0).unwrap();
        assert_eq!(
            entry.get("cache_scope").and_then(|v| v.as_str()),
            Some("user")
        );
        assert!(entry.get("ttl_ms").is_none());
    });
}

/// Task 218 PARITY: tools/mcp/schema_cache.py @ a6d60ed + upstream
/// tests/tools/mcp/test_mcp_schema_cache_ttl.py:36-44 — a TTL'd entry ALWAYS
/// rewrites on reconfirmation (identical payload included), so `written_at`
/// advances: expiry is anchored to the newest confirmation, never the
/// original write. `ttl_ms` round-trips on the served entry.
#[test]
fn ttl_rewrite_advances_written_at() {
    use hermes_tools::mcp_schema_cache::{get_cached_entry_at, write_cache_entry_at};
    let dir = temp("ttl-rewrite");
    with_home(&dir, || {
        write_cache_entry_at("srv", "fp", vec![], None, Some(60_000.0), None, 100.0);
        let first = get_cached_entry_at("srv", "fp", 100.1)
            .expect("entry within ttl")
            .get("written_at")
            .and_then(Value::as_f64)
            .expect("written_at");
        // Identical payload, later live reconfirmation: must still rewrite.
        write_cache_entry_at("srv", "fp", vec![], None, Some(60_000.0), None, 150.0);
        let entry = get_cached_entry_at("srv", "fp", 150.1).expect("entry still fresh");
        let second = entry
            .get("written_at")
            .and_then(Value::as_f64)
            .expect("written_at");
        assert!(second > first, "TTL'd rewrite must advance written_at");
        assert_eq!(entry.get("ttl_ms").and_then(Value::as_f64), Some(60_000.0));
    });
}

/// PARITY: `_load_all` returns {} when top-level JSON is not a dict
/// (upstream `isinstance(data, dict)` guard).
#[test]
fn non_dict_top_level_is_tolerated() {
    let tmp = temp("non_dict_top_level_is_tolerated");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let dir = tmp.join("cache");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mcp_schema_cache.json"), "[1,2]").unwrap();
        assert!(get_cached_entry("srv", "fp").is_none());
        write_cache_entry("srv", "fp", vec![], Some(vec![]));
        assert!(has_cached_entry("srv", "fp"));
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

/// PARITY: upstream reads with utf-8-sig, so a BOM-prefixed cache parses.
#[test]
fn bom_prefixed_cache_parses() {
    let tmp = temp("bom_prefixed_cache_parses");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let tools = vec![json!({"name": "t1"})];
        write_cache_entry("srv", "fp", tools.clone(), Some(vec![]));
        let path = tmp.join("cache").join("mcp_schema_cache.json");
        let raw = std::fs::read(&path).unwrap();
        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.extend_from_slice(&raw);
        std::fs::write(&path, bom).unwrap();
        let entry = get_cached_entry("srv", "fp").expect("BOM file must parse");
        assert_eq!(tools_from_cache_entry(&entry), tools);
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

/// PARITY: upstream `if cache_scope:` skips empty strings.
#[test]
fn empty_cache_scope_is_not_persisted() {
    use hermes_tools::mcp_schema_cache::write_cache_entry_at;
    let tmp = temp("empty_cache_scope_is_not_persisted");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        write_cache_entry_at("srv", "fp", vec![], None, None, Some(""), 0.0);
        let entry = get_cached_entry("srv", "fp").unwrap();
        assert!(entry.get("cache_scope").is_none());
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

/// PARITY: upstream-shaped write with implicit clock round-trips TTL/scope.
#[test]
fn full_write_with_implicit_clock_round_trips() {
    use hermes_tools::mcp_schema_cache::write_cache_entry_full;
    let tmp = temp("full_write_with_implicit_clock_round_trips");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        write_cache_entry_full(
            "srv",
            "fp",
            vec![json!({"name": "t"})],
            None,
            Some(60_000.0),
            Some("private"),
        );
        let entry = get_cached_entry("srv", "fp").expect("fresh TTL entry");
        assert_eq!(entry.get("ttl_ms").and_then(Value::as_f64), Some(60_000.0));
        assert!(entry.get("written_at").and_then(Value::as_f64).is_some());
        assert_eq!(
            entry.get("cache_scope").and_then(Value::as_str),
            Some("private")
        );
    });
    let _ = std::fs::remove_dir_all(&tmp);
}
