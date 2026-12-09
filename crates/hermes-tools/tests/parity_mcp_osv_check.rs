//! Parity tests for `tools/mcp/osv_check.py` @ a6d60ed (269 LOC).
//! Upstream has no dedicated test file (missing-test gap); cases derive
//! from the upstream module as oracle, entry-for-entry.

use hermes_tools::mcp_osv_check::{
    cache_get, cache_get_at, cache_put, cache_put_at, cache_ttl_secs, check_package_with_query,
    disk_cache_path, filter_mal_advisories, format_blocked, infer_ecosystem, osv_endpoint,
    parse_npm_package, parse_package_from_args, parse_pypi_package, query_osv,
    reset_cache_for_tests, reset_disk_loaded_for_tests, CacheKey,
};
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpListener;

static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn with_temp_home(name: &str, f: impl FnOnce(&std::path::Path)) {
    let _guard = TEST_LOCK.lock().unwrap();
    let tmp = std::env::temp_dir().join(format!(
        "hermes_osv_{}_{}_{}",
        name,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    let token = hermes_constants::home::set_hermes_home_override(Some(&tmp));
    reset_cache_for_tests();
    // Save env to restore after.
    let old_endpoint = std::env::var("OSV_ENDPOINT").ok();
    let old_ttl = std::env::var("OSV_CHECK_CACHE_TTL").ok();
    // SAFETY: serialized by TEST_LOCK; no other test mutates env concurrently.
    unsafe {
        std::env::remove_var("OSV_ENDPOINT");
        std::env::remove_var("OSV_CHECK_CACHE_TTL");
    }
    f(&tmp);
    if let Some(v) = old_endpoint {
        // SAFETY: serialized by TEST_LOCK.
        unsafe {
            std::env::set_var("OSV_ENDPOINT", v);
        }
    } else {
        // SAFETY: serialized by TEST_LOCK.
        unsafe {
            std::env::remove_var("OSV_ENDPOINT");
        }
    }
    if let Some(v) = old_ttl {
        // SAFETY: serialized by TEST_LOCK.
        unsafe {
            std::env::set_var("OSV_CHECK_CACHE_TTL", v);
        }
    } else {
        // SAFETY: serialized by TEST_LOCK.
        unsafe {
            std::env::remove_var("OSV_CHECK_CACHE_TTL");
        }
    }
    hermes_constants::home::reset_hermes_home_override(token);
    reset_cache_for_tests();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn infer_ecosystem_matches_only_shims() {
    assert_eq!(infer_ecosystem("npx"), Some("npm"));
    assert_eq!(infer_ecosystem("npx.cmd"), Some("npm"));
    assert_eq!(infer_ecosystem("uvx"), Some("PyPI"));
    assert_eq!(infer_ecosystem("uvx.cmd"), Some("PyPI"));
    assert_eq!(infer_ecosystem("uvx.exe"), Some("PyPI"));
    assert_eq!(infer_ecosystem("pipx"), Some("PyPI"));
    assert_eq!(infer_ecosystem("pipx.exe"), Some("PyPI"));
    // Case-insensitive + both separators (Windows config on POSIX).
    assert_eq!(infer_ecosystem("/usr/local/bin/npx"), Some("npm"));
    assert_eq!(infer_ecosystem("C:\\tools\\uvx.exe"), Some("PyPI"));
    assert_eq!(infer_ecosystem("C:/tools/pipx.exe"), Some("PyPI"));
    assert_eq!(infer_ecosystem("NPX"), Some("npm"));
    assert_eq!(infer_ecosystem("/opt/UVX"), Some("PyPI"));
    // Lookalikes stay fail-open.
    assert_eq!(infer_ecosystem("npxx"), None);
    assert_eq!(infer_ecosystem("my-npx"), None);
    assert_eq!(infer_ecosystem("uv"), None);
    assert_eq!(infer_ecosystem("pip"), None);
    assert_eq!(infer_ecosystem("node"), None);
    assert_eq!(infer_ecosystem("python"), None);
    assert_eq!(infer_ecosystem(""), None);
}

#[test]
fn parse_npm_package_shapes() {
    assert_eq!(
        parse_npm_package("@scope/name"),
        (Some("@scope/name".to_string()), None)
    );
    assert_eq!(
        parse_npm_package("@scope/name@1.2.3"),
        (
            Some("@scope/name".to_string()),
            Some("1.2.3".to_string())
        )
    );
    assert_eq!(
        parse_npm_package("left-pad@1.3.0"),
        (Some("left-pad".to_string()), Some("1.3.0".to_string()))
    );
    // `@latest` reads as no version.
    assert_eq!(
        parse_npm_package("left-pad@latest"),
        (Some("left-pad".to_string()), None)
    );
    assert_eq!(
        parse_npm_package("left-pad"),
        (Some("left-pad".to_string()), None)
    );
    // Bare scope without slash keeps token, no version.
    assert_eq!(
        parse_npm_package("@scope"),
        (Some("@scope".to_string()), None)
    );
}

#[test]
fn parse_pypi_package_shapes() {
    assert_eq!(
        parse_pypi_package("requests"),
        (Some("requests".to_string()), None)
    );
    assert_eq!(
        parse_pypi_package("requests==2.31.0"),
        (
            Some("requests".to_string()),
            Some("2.31.0".to_string())
        )
    );
    assert_eq!(
        parse_pypi_package("pkg[extra]==1.0"),
        (Some("pkg".to_string()), Some("1.0".to_string()))
    );
    assert_eq!(
        parse_pypi_package("pkg[extra]"),
        (Some("pkg".to_string()), None)
    );
    assert_eq!(
        parse_pypi_package("my-pkg_2.name==0.1"),
        (
            Some("my-pkg_2.name".to_string()),
            Some("0.1".to_string())
        )
    );
}

#[test]
fn parse_package_from_args_skips_flags() {
    // Simple package token.
    assert_eq!(
        parse_package_from_args(&["-y", "@scope/pkg@1.0"], "npm"),
        (
            Some("@scope/pkg".to_string()),
            Some("1.0".to_string())
        )
    );
    // Explicit install target wins over binary.
    assert_eq!(
        parse_package_from_args(&["--package=target-pkg", "bin"], "npm"),
        (Some("target-pkg".to_string()), None)
    );
    assert_eq!(
        parse_package_from_args(&["--package", "target-pkg"], "npm"),
        (Some("target-pkg".to_string()), None)
    );
    assert_eq!(
        parse_package_from_args(&["-p", "target-pkg"], "npm"),
        (Some("target-pkg".to_string()), None)
    );
    // Flags skipped, first positional wins.
    assert_eq!(
        parse_package_from_args(&["--yes", "--verbose", "pkg"], "npm"),
        (Some("pkg".to_string()), None)
    );
    // PyPI path.
    assert_eq!(
        parse_package_from_args(&["requests==2.0"], "PyPI"),
        (
            Some("requests".to_string()),
            Some("2.0".to_string())
        )
    );
    // No token.
    assert_eq!(
        parse_package_from_args(&[], "npm"),
        (None, None)
    );
    assert_eq!(
        parse_package_from_args(&["--yes", "-q"], "npm"),
        (None, None)
    );
    // Dangling --package with no value.
    assert_eq!(
        parse_package_from_args(&["--package"], "npm"),
        (None, None)
    );
    // Unknown ecosystem falls back to raw token.
    assert_eq!(
        parse_package_from_args(&["something"], "other"),
        (Some("something".to_string()), None)
    );
}

#[test]
fn mal_filter_keeps_only_mal() {
    let vulns = vec![
        json!({"id": "MAL-2024-1", "summary": "evil"}),
        json!({"id": "CVE-2024-1234", "summary": "bug"}),
        json!({"id": "GHSA-xxxx-yyyy", "summary": "advisory"}),
        json!({"summary": "no id"}),
        json!({"id": "MAL-2024-2"}),
    ];
    let out = filter_mal_advisories(&vulns);
    assert_eq!(out.len(), 2);
    assert_eq!(out[0]["id"], "MAL-2024-1");
    assert_eq!(out[1]["id"], "MAL-2024-2");
    assert!(out.iter().all(|v| v["id"]
        .as_str()
        .is_some_and(|id| id.starts_with("MAL-"))));
}

#[test]
fn blocked_message_format_matches_upstream() {
    let malware = vec![
        json!({"id": "MAL-2024-1", "summary": "first evil package"}),
        json!({"id": "MAL-2024-2", "summary": "second"}),
    ];
    let msg = format_blocked("evil-pkg", "npm", &malware);
    assert_eq!(
        msg,
        "BLOCKED: Package 'evil-pkg' (npm) has known malware advisories: MAL-2024-1, MAL-2024-2. Details: first evil package; second"
    );
    // Missing summary falls back to id; only first 3 listed.
    let four = vec![
        json!({"id": "MAL-1"}),
        json!({"id": "MAL-2"}),
        json!({"id": "MAL-3"}),
        json!({"id": "MAL-4"}),
    ];
    let msg = format_blocked("p", "PyPI", &four);
    assert!(msg.contains("MAL-1, MAL-2, MAL-3"));
    assert!(!msg.contains("MAL-4"));
    // Summary truncated to 100 chars.
    let long = "x".repeat(150);
    let msg = format_blocked("p", "npm", &[json!({"id": "MAL-9", "summary": long})]);
    let details = msg.split("Details: ").nth(1).unwrap();
    assert_eq!(details.chars().count(), 100);
}

#[test]
fn cache_hit_miss_and_expiry() {
    with_temp_home("hit_miss", |_| {
        let key = CacheKey::new("npm", "pkg-hit", None);
        let (hit, _) = cache_get(&key);
        assert!(!hit);
        cache_put_at(key.clone(), Some("BLOCKED: x".to_string()), 1000.0);
        let (hit, val) = cache_get_at(&key, 1000.0 + 10.0);
        assert!(hit);
        assert_eq!(val, Some("BLOCKED: x".to_string()));
        // Clean (None) verdicts are reusable too.
        let clean = CacheKey::new("npm", "pkg-clean", None);
        cache_put_at(clean.clone(), None, 2000.0);
        let (hit, val) = cache_get_at(&clean, 2000.0 + 5.0);
        assert!(hit);
        assert_eq!(val, None);
        // Expired entry misses and is removed.
        let (hit, _) = cache_get_at(&key, 1000.0 + 3600.0 + 1.0);
        assert!(!hit);
        let (hit, _) = cache_get_at(&key, 1000.0 + 3600.0 + 2.0);
        assert!(!hit);
    });
}

#[test]
fn disk_cache_roundtrip_and_expiry_skipped() {
    with_temp_home("disk_roundtrip", |tmp| {
        let key = CacheKey::new("npm", "disk-pkg", Some("1.0"));
        cache_put(key.clone(), Some("BLOCKED: disk".to_string()));
        assert!(tmp.join("cache").join("osv_check.json").exists());
        // Simulate restart: clear memory, keep file, force reload.
        reset_cache_for_tests();
        let (hit, val) = cache_get(&key);
        assert!(hit);
        assert_eq!(val, Some("BLOCKED: disk".to_string()));
        // Expired disk entries are skipped.
        let expired_key = CacheKey::new("npm", "expired-pkg", None);
        let data = json!({
            "version": 1,
            "entries": {
                expired_key.disk_key_for_tests(): {"expiry": 1.0, "result": "BLOCKED: old"}
            }
        });
        std::fs::write(
            tmp.join("cache").join("osv_check.json"),
            serde_json::to_string(&data).unwrap(),
        )
        .unwrap();
        reset_cache_for_tests();
        let (hit, _) = cache_get(&expired_key);
        assert!(!hit);
    });
}

#[test]
fn disk_cache_malformed_and_version_mismatch_skipped() {
    with_temp_home("disk_malformed", |tmp| {
        let path = tmp.join("cache").join("osv_check.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // Malformed JSON: unrecoverable, latch set, no spin.
        std::fs::write(&path, "{not json").unwrap();
        reset_cache_for_tests();
        let (hit, _) = cache_get(&CacheKey::new("npm", "x", None));
        assert!(!hit);
        // Wrong version skipped.
        std::fs::write(
            &path,
            serde_json::to_string(&json!({"version": 999, "entries": {}})).unwrap(),
        )
        .unwrap();
        reset_cache_for_tests();
        let (hit, _) = cache_get(&CacheKey::new("npm", "x", None));
        assert!(!hit);
        // Non-dict entries skipped.
        std::fs::write(&path, serde_json::to_string(&json!({"version": 1})).unwrap()).unwrap();
        reset_cache_for_tests();
        let (hit, _) = cache_get(&CacheKey::new("npm", "x", None));
        assert!(!hit);
    });
}

#[test]
fn disk_cache_does_not_reverse_memory_overwrite() {
    with_temp_home("disk_no_reverse", |tmp| {
        let key = CacheKey::new("npm", "race-pkg", None);
        cache_put(key.clone(), Some("BLOCKED: memory".to_string()));
        // Stale disk copy underneath the newer in-memory verdict.
        let path = tmp.join("cache").join("osv_check.json");
        let stale = json!({
            "version": 1,
            "entries": {
                key.disk_key_for_tests(): {"expiry": 9999999999.0, "result": "BLOCKED: stale"}
            }
        });
        std::fs::write(&path, serde_json::to_string(&stale).unwrap()).unwrap();
        // Force a disk reload without clearing memory: the newer
        // in-memory verdict must win.
        reset_disk_loaded_for_tests();
        let (hit, val) = cache_get(&key);
        assert!(hit);
        assert_eq!(val, Some("BLOCKED: memory".to_string()));
    });
}

#[test]
fn check_unknown_command_and_missing_package_are_fail_open() {
    with_temp_home("fail_open_args", |_| {
        let called = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let c = called.clone();
        let out = check_package_with_query("node", &["pkg"], move |_, _, _| {
            c.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(vec![])
        });
        assert_eq!(out, None);
        assert!(!called.load(std::sync::atomic::Ordering::SeqCst));
        // Missing package token.
        let out = check_package_with_query("npx", &[], |_, _, _| {
            panic!("query must not run without a package")
        });
        assert_eq!(out, None);
    });
}

#[test]
fn check_uses_cache_without_network() {
    with_temp_home("check_cache", |_| {
        let key = CacheKey::new("npm", "cached-evil", None);
        cache_put(
            key,
            Some("BLOCKED: Package 'cached-evil' (npm) has known malware advisories: MAL-1. Details: evil".to_string()),
        );
        let out = check_package_with_query("npx", &["cached-evil"], |_, _, _| {
            panic!("cached verdict must not query")
        });
        assert!(out.is_some_and(|s| s.contains("MAL-1")));
        let key = CacheKey::new("npm", "cached-clean", None);
        cache_put(key, None);
        let out = check_package_with_query("npx", &["cached-clean"], |_, _, _| {
            panic!("cached clean must not query")
        });
        assert_eq!(out, None);
    });
}

#[test]
fn check_network_error_is_fail_open_and_not_cached() {
    with_temp_home("check_fail_open", |_| {
        let args = ["fail-pkg-err-not-cached"];
        let out = check_package_with_query("npx", &args, |_, _, _| Err("boom".to_string()));
        assert_eq!(out, None);
        // Error was NOT cached: a later MAL verdict is returned.
        let out = check_package_with_query("npx", &args, |_, _, _| {
            Ok(vec![json!({"id": "MAL-2024-9", "summary": "evil"})])
        });
        assert!(out.is_some_and(|s| s.starts_with("BLOCKED: Package 'fail-pkg-err-not-cached'")));
    });
}

#[test]
fn check_formats_first_three_with_truncation() {
    with_temp_home("check_format", |_| {
        let long = "y".repeat(200);
        let out = check_package_with_query("uvx", &["fmt-pkg-trim"], |_, _, _| {
            Ok(vec![
                json!({"id": "MAL-A", "summary": "s1"}),
                json!({"id": "MAL-B"}),
                json!({"id": "MAL-C", "summary": long}),
                json!({"id": "MAL-D", "summary": "ignored"}),
            ])
        })
        .unwrap();
        assert!(out.contains("MAL-A, MAL-B, MAL-C"));
        assert!(!out.contains("MAL-D"));
        assert!(out.contains("MAL-B; "));
    });
}

#[test]
fn query_osv_filters_mal_over_local_http() {
    // Local double: real HTTP transport, canned OSV payload.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let body = serde_json::to_string(&json!({
        "vulns": [
            {"id": "MAL-2024-77", "summary": "evil"},
            {"id": "CVE-2024-0001", "summary": "plain bug"},
        ]
    }))
    .unwrap();
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = vec![0u8; 8192];
        let _ = stream.read(&mut buf);
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(resp.as_bytes());
    });
    with_temp_home("query_local", |_| {
        // SAFETY: serialized by TEST_LOCK.
        unsafe {
            std::env::set_var("OSV_ENDPOINT", format!("http://{addr}"));
        }
        let out = query_osv("some-pkg", "npm", None).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["id"], "MAL-2024-77");
    });
    let _ = handle.join();
}

#[test]
fn query_osv_error_on_refused_connection() {
    with_temp_home("query_err", |_| {
        // SAFETY: serialized by TEST_LOCK.
        unsafe {
            std::env::set_var("OSV_ENDPOINT", "http://127.0.0.1:1");
        }
        assert!(query_osv("pkg", "npm", None).is_err());
    });
}

#[test]
fn endpoint_and_ttl_env() {
    with_temp_home("env_defaults", |_| {
        assert_eq!(osv_endpoint(), "https://api.osv.dev/v1/query");
        assert_eq!(cache_ttl_secs(), 3600.0);
        // SAFETY: serialized by TEST_LOCK.
        unsafe {
            std::env::set_var("OSV_ENDPOINT", "http://example.invalid/q");
            std::env::set_var("OSV_CHECK_CACHE_TTL", "60");
        }
        assert_eq!(osv_endpoint(), "http://example.invalid/q");
        assert_eq!(cache_ttl_secs(), 60.0);
        // SAFETY: serialized by TEST_LOCK.
        unsafe {
            std::env::set_var("OSV_CHECK_CACHE_TTL", "bogus");
        }
        assert_eq!(cache_ttl_secs(), 3600.0);
    });
}

#[test]
fn disk_path_lives_under_hermes_home() {
    with_temp_home("disk_path", |tmp| {
        let path = disk_cache_path().unwrap();
        assert_eq!(path, tmp.join("cache").join("osv_check.json"));
        assert!(tmp.join("cache").is_dir());
    });
}
