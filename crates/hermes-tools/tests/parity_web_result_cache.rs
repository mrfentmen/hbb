//! Parity oracles for `tools/web_result_cache.py` @ a6d60ed.
//!
//! Mirrors `tests/tools/test_web_result_cache.py` (338 lines): bucketing,
//! normalization, slicing, search-memo hit/miss/expiry/failure/disable/copy,
//! single-flight coalescing, extract roundtrip/expiry/format/provider keys,
//! oversize refusal, local-dev refusal, public-URL caching, exempt hosts,
//! tamper/missing/corrupt index, disable flag, index eviction, TTL clamping.
//! Final-URL compare-and-set and CRLF normalization cover
//! `tests/tools/test_web_extract_cache_final_url.py` intent at the unit
//! level (the dispatch-level re-gating lives in an unported module).

use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Barrier, Mutex,
};

use serde_json::{json, Map, Value};

use hermes_tools::web_result_cache::{
    bucket_limit, cache_enabled, content_sha, extract_cache_get, extract_cache_put,
    extract_cache_record_final_url, normalize_query, save_index, set_cache_dir_for_test,
    set_index_max_entries_for_test, set_web_config_for_test, slice_search_response, ttl_seconds,
    url_digest, ExtractHit, SearchMemo, INDEX_FILENAME, INDEX_MAX_ENTRIES, MAX_STORED_TEXT_CHARS,
};

struct IsolatedCache {
    _td: tempfile::TempDir,
    dir: PathBuf,
}

impl IsolatedCache {
    fn new() -> Self {
        let td = tempfile::TempDir::new().unwrap();
        let dir = td.path().join("cache").join("web");
        std::fs::create_dir_all(&dir).unwrap();
        set_cache_dir_for_test(Some(dir.clone()));
        set_web_config_for_test(None);
        set_index_max_entries_for_test(None);
        Self { _td: td, dir }
    }

    fn index_path(&self) -> PathBuf {
        self.dir.join(INDEX_FILENAME)
    }

    fn read_index(&self) -> Value {
        let text = std::fs::read_to_string(self.index_path()).unwrap();
        serde_json::from_str(&text).unwrap()
    }
}

impl Drop for IsolatedCache {
    fn drop(&mut self) {
        set_cache_dir_for_test(None);
        set_web_config_for_test(None);
        set_index_max_entries_for_test(None);
    }
}

struct ConfigGuard;

impl ConfigGuard {
    fn set(config: Value) -> Self {
        set_web_config_for_test(Some(config));
        ConfigGuard
    }
}

impl Drop for ConfigGuard {
    fn drop(&mut self) {
        set_web_config_for_test(None);
    }
}

fn ok_response(n: usize) -> Value {
    json!({
        "success": true,
        "data": {"web": (0..n).map(|i| json!({
            "title": format!("t{i}"),
            "url": format!("https://e.com/{i}"),
            "description": "d",
        })).collect::<Vec<_>>()}
    })
}

fn web_len(v: &Value) -> usize {
    v.get("data")
        .and_then(|d| d.get("web"))
        .and_then(Value::as_array)
        .map(|w| w.len())
        .unwrap_or(usize::MAX)
}

fn wall_now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

// ── bucketing / normalization ──────────────────────────────────────────────

#[test]
fn bucket_limit_rounds_up() {
    assert_eq!(bucket_limit(1), 10);
    assert_eq!(bucket_limit(10), 10);
    assert_eq!(bucket_limit(11), 20);
    assert_eq!(bucket_limit(50), 50);
    assert_eq!(bucket_limit(99), 100);
    assert_eq!(bucket_limit(500), 100);
}

#[test]
fn normalize_query_folds_case_and_whitespace() {
    assert_eq!(normalize_query("  Weather  in\tVegas "), "weather in vegas");
    assert_eq!(normalize_query(""), "");
}

#[test]
fn slice_search_response_trims_to_requested_limit() {
    let full = ok_response(10);
    let sliced = slice_search_response(&full, 3);
    assert_eq!(web_len(&sliced), 3);
    assert_eq!(web_len(&full), 10);
    let untouched = slice_search_response(&full, 10);
    assert_eq!(web_len(&untouched), 10);
}

// ── search memo ────────────────────────────────────────────────────────────

#[test]
fn search_memo_hit_within_ttl() {
    let memo = SearchMemo::new();
    memo.store("firecrawl", "weather in vegas", 5, &ok_response(10));
    let hit = memo.lookup("firecrawl", "Weather In Vegas", 8);
    assert!(hit.is_some_and(|h| h.get("success").and_then(Value::as_bool) == Some(true)));
}

#[test]
fn search_memo_miss_across_providers_and_buckets() {
    let memo = SearchMemo::new();
    memo.store("firecrawl", "q", 5, &ok_response(10));
    assert!(memo.lookup("keenable", "q", 5).is_none());
    assert!(memo.lookup("firecrawl", "q", 15).is_none());
    assert!(memo.lookup("firecrawl", "other", 5).is_none());
}

#[test]
fn search_memo_expires_after_ttl() {
    let memo = SearchMemo::new();
    memo.store_at("firecrawl", "q", 5, &ok_response(10), 1000.0);
    assert!(memo.lookup_at("firecrawl", "q", 5, 1000.0).is_some());
    assert!(memo.lookup_at("firecrawl", "q", 5, 1000.0 + 100.0 * 3600.0).is_none());
}

#[test]
fn search_memo_never_caches_failures() {
    let memo = SearchMemo::new();
    memo.store("firecrawl", "q", 5, &json!({"success": false, "error": "boom"}));
    assert!(memo.lookup("firecrawl", "q", 5).is_none());
}

#[test]
fn search_memo_disabled_by_config() {
    let _cache = IsolatedCache::new();
    let _cfg = ConfigGuard::set(json!({"cache_enabled": false}));
    assert!(!cache_enabled());
    let memo = SearchMemo::new();
    memo.store("firecrawl", "q", 5, &ok_response(10));
    assert!(memo.lookup("firecrawl", "q", 5).is_none());
}

#[test]
fn search_memo_hit_returns_copy() {
    let memo = SearchMemo::new();
    memo.store("firecrawl", "q", 5, &ok_response(10));
    let mut first = memo.lookup("firecrawl", "q", 5).unwrap();
    first["data"]["web"].as_array_mut().unwrap().clear();
    let second = memo.lookup("firecrawl", "q", 5).unwrap();
    assert_eq!(web_len(&second), 10);
}

#[test]
fn single_flight_coalesces_concurrent_identical_queries() {
    let memo = Arc::new(SearchMemo::new());
    let calls = Arc::new(AtomicUsize::new(0));
    let barrier = Arc::new(Barrier::new(2));
    let results = Arc::new(Mutex::new(Vec::new()));
    let mut handles = Vec::new();
    for _ in 0..2 {
        let memo = Arc::clone(&memo);
        let calls = Arc::clone(&calls);
        let barrier = Arc::clone(&barrier);
        let results = Arc::clone(&results);
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            let mut resp = memo.lookup("p", "q", 5);
            if resp.is_none() {
                let lock = memo.flight_lock("p", "q", 5);
                let _guard = lock.lock().unwrap();
                resp = memo.lookup("p", "q", 5);
                if resp.is_none() {
                    calls.fetch_add(1, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    let paid = ok_response(10);
                    memo.store("p", "q", 5, &paid);
                    resp = Some(paid);
                }
            }
            results.lock().unwrap().push(resp.unwrap());
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let results = results.lock().unwrap();
    assert_eq!(results.len(), 2);
    assert!(results.iter().all(|r| r.get("success").and_then(Value::as_bool) == Some(true)));
}

// ── extract cache ──────────────────────────────────────────────────────────

#[test]
fn extract_cache_roundtrip() {
    let _cache = IsolatedCache::new();
    assert!(extract_cache_put("https://example.com/a", "hello world", "T", None, None));
    let hit: Option<ExtractHit> = extract_cache_get("https://example.com/a", None, None);
    let hit = hit.unwrap();
    assert_eq!(hit.content, "hello world");
    assert_eq!(hit.title, "T");
    assert!(hit.cached);
    assert_eq!(hit.final_url, "https://example.com/a");
}

#[test]
fn extract_cache_expired_entry_is_miss() {
    let cache = IsolatedCache::new();
    assert!(extract_cache_put("https://e.com", "x", "", None, None));
    let digest = url_digest("https://e.com", None, None);
    let mut index = cache.read_index();
    index[&digest]["fetched_at"] = json!(0.0);
    std::fs::write(cache.index_path(), serde_json::to_string(&index).unwrap()).unwrap();
    assert!(extract_cache_get("https://e.com", None, None).is_none());
}

#[test]
fn extract_cache_format_participates_in_key() {
    let _cache = IsolatedCache::new();
    assert!(extract_cache_put("https://e.com", "md content", "", Some("markdown"), None));
    assert!(extract_cache_get("https://e.com", Some("html"), None).is_none());
    let hit = extract_cache_get("https://e.com", Some("markdown"), None).unwrap();
    assert_eq!(hit.content, "md content");
}

#[test]
fn extract_cache_formats_do_not_overwrite_each_other() {
    let _cache = IsolatedCache::new();
    assert!(extract_cache_put("https://e.com/page", "# MARKDOWN VERSION", "", Some("markdown"), None));
    assert!(extract_cache_put("https://e.com/page", "<h1>HTML VERSION</h1>", "", Some("html"), None));
    let md = extract_cache_get("https://e.com/page", Some("markdown"), None).unwrap();
    let html = extract_cache_get("https://e.com/page", Some("html"), None).unwrap();
    assert_eq!(md.content, "# MARKDOWN VERSION");
    assert_eq!(html.content, "<h1>HTML VERSION</h1>");
}

#[test]
fn extract_cache_provider_participates_in_key() {
    let _cache = IsolatedCache::new();
    assert!(extract_cache_put("https://e.com/p", "firecrawl version", "", None, Some("firecrawl")));
    assert!(extract_cache_get("https://e.com/p", None, Some("keenable")).is_none());
    let hit = extract_cache_get("https://e.com/p", None, Some("firecrawl")).unwrap();
    assert_eq!(hit.content, "firecrawl version");
}

#[test]
fn extract_cache_oversized_page_not_indexed() {
    let _cache = IsolatedCache::new();
    let big = "x".repeat(MAX_STORED_TEXT_CHARS + 1);
    assert!(!extract_cache_put("https://big.com", &big, "", None, None));
    assert!(extract_cache_get("https://big.com", None, None).is_none());
}

#[test]
fn extract_cache_never_caches_local_dev_urls() {
    let _cache = IsolatedCache::new();
    for url in [
        "http://localhost:3000/app",
        "http://localhost:5173",
        "http://127.0.0.1:8080/preview",
        "http://[::1]:3000/",
        "http://192.168.1.44/dashboard",
        "http://10.0.0.5:8000/api/docs",
        "http://172.16.0.9/",
        "http://myapp.local/",
        "http://devbox/page",
        "http://preview.localhost/artifact",
    ] {
        assert!(!extract_cache_put(url, "stale build output", "", None, None), "{url}");
        assert!(extract_cache_get(url, None, None).is_none(), "{url}");
    }
}

#[test]
fn extract_cache_public_urls_still_cache() {
    let _cache = IsolatedCache::new();
    for url in ["https://example.com/page", "https://docs.python.org/3/"] {
        assert!(extract_cache_put(url, "public content", "", None, None), "{url}");
        let hit = extract_cache_get(url, None, None).unwrap();
        assert_eq!(hit.content, "public content");
    }
}

#[test]
fn exempt_host_never_cached() {
    let _cache = IsolatedCache::new();
    for (pattern, url) in [
        ("mysite.vercel.app", "https://mysite.vercel.app/page"),
        ("MYSITE.VERCEL.APP", "https://mysite.vercel.app/page"),
        ("*.ngrok-free.app", "https://abc123.ngrok-free.app/"),
        ("mysite.dev", "https://preview.mysite.dev/build/7"),
        ("mysite.dev", "https://mysite.dev/"),
    ] {
        let _cfg = ConfigGuard::set(json!({"cache_exempt_hosts": [pattern]}));
        assert!(!extract_cache_put(url, "stale staging build", "", None, None), "{pattern} {url}");
        assert!(extract_cache_get(url, None, None).is_none(), "{pattern} {url}");
    }
}

#[test]
fn non_matching_host_still_caches() {
    let _cache = IsolatedCache::new();
    let _cfg = ConfigGuard::set(json!({"cache_exempt_hosts": ["mysite.vercel.app"]}));
    assert!(extract_cache_put("https://docs.python.org/3/", "cached fine", "", None, None));
    let hit = extract_cache_get("https://docs.python.org/3/", None, None).unwrap();
    assert_eq!(hit.content, "cached fine");
}

#[test]
fn suffix_cannot_match_lookalike_domain() {
    let _cache = IsolatedCache::new();
    let _cfg = ConfigGuard::set(json!({"cache_exempt_hosts": ["mysite.dev"]}));
    assert!(extract_cache_put("https://evilmysite.dev/x", "content", "", None, None));
    assert!(extract_cache_get("https://evilmysite.dev/x", None, None).is_some());
}

#[test]
fn garbage_config_fails_open_to_caching() {
    let _cache = IsolatedCache::new();
    let _cfg = ConfigGuard::set(json!({"cache_exempt_hosts": "not-a-list"}));
    assert!(extract_cache_put("https://example.com/a", "content", "", None, None));
    assert!(extract_cache_get("https://example.com/a", None, None).is_some());
}

#[test]
fn exemption_applies_at_get_time_too() {
    let _cache = IsolatedCache::new();
    assert!(extract_cache_put("https://mysite.vercel.app/p", "old build", "", None, None));
    let _cfg = ConfigGuard::set(json!({"cache_exempt_hosts": ["mysite.vercel.app"]}));
    assert!(extract_cache_get("https://mysite.vercel.app/p", None, None).is_none());
}

#[test]
fn extract_cache_tampered_index_path_is_miss() {
    let cache = IsolatedCache::new();
    let outside = cache._td.path().join("outside.md");
    std::fs::write(&outside, "secret").unwrap();
    let mut index = Map::new();
    index.insert(
        url_digest("https://evil.com", None, None),
        json!({
            "url": "https://evil.com",
            "file": outside.to_string_lossy(),
            "title": "",
            "fetched_at": wall_now(),
        }),
    );
    std::fs::write(cache.index_path(), serde_json::to_string(&index).unwrap()).unwrap();
    assert!(extract_cache_get("https://evil.com", None, None).is_none());
}

#[test]
fn extract_cache_missing_file_is_miss() {
    let cache = IsolatedCache::new();
    let mut index = Map::new();
    index.insert(
        url_digest("https://gone.com", None, None),
        json!({
            "url": "https://gone.com",
            "file": cache.dir.join("pruned.md").to_string_lossy(),
            "title": "",
            "fetched_at": wall_now(),
        }),
    );
    std::fs::write(cache.index_path(), serde_json::to_string(&index).unwrap()).unwrap();
    assert!(extract_cache_get("https://gone.com", None, None).is_none());
}

#[test]
fn extract_cache_corrupt_index_is_empty() {
    let cache = IsolatedCache::new();
    std::fs::write(cache.index_path(), "{not json").unwrap();
    assert!(extract_cache_get("https://any.com", None, None).is_none());
}

#[test]
fn extract_cache_disabled_by_config() {
    let _cache = IsolatedCache::new();
    assert!(extract_cache_put("https://e.com", "x", "", None, None));
    let _cfg = ConfigGuard::set(json!({"cache_enabled": false}));
    assert!(extract_cache_get("https://e.com", None, None).is_none());
}

#[test]
fn index_eviction_keeps_newest() {
    let cache = IsolatedCache::new();
    set_index_max_entries_for_test(Some(3));
    let now = wall_now();
    let mut index = Map::new();
    for i in 0..6 {
        index.insert(format!("digest{i}"), json!({"url": format!("u{i}"), "file": "f", "fetched_at": now + i as f64}));
    }
    save_index(&index);
    let saved: Value = cache.read_index();
    let map = saved.as_object().unwrap();
    assert_eq!(map.len(), 3);
    assert!(map.contains_key("digest3"));
    assert!(map.contains_key("digest4"));
    assert!(map.contains_key("digest5"));
    assert_eq!(INDEX_MAX_ENTRIES, 500);
}

#[test]
fn ttl_clamping() {
    let _cache = IsolatedCache::new();
    let _a = ConfigGuard::set(json!({"cache_ttl_minutes": 0}));
    assert_eq!(ttl_seconds(), 60.0);
    drop(_a);
    let _b = ConfigGuard::set(json!({"cache_ttl_minutes": 99999}));
    assert_eq!(ttl_seconds(), 1440.0 * 60.0);
    drop(_b);
    let _c = ConfigGuard::set(json!({"cache_ttl_minutes": "bogus"}));
    assert_eq!(ttl_seconds(), 20.0 * 60.0);
}

#[test]
fn final_url_recorded_and_served_on_hit() {
    let _cache = IsolatedCache::new();
    assert!(extract_cache_put("https://redirector.example/to-target", "TARGET PAGE", "Target", None, None));
    extract_cache_record_final_url(
        "https://redirector.example/to-target",
        "https://target.example/",
        "TARGET PAGE",
        None,
        None,
    );
    let hit = extract_cache_get("https://redirector.example/to-target", None, None).unwrap();
    assert_eq!(hit.content, "TARGET PAGE");
    assert_eq!(hit.final_url, "https://target.example/");
}

#[test]
fn late_final_url_never_retargets_another_body() {
    let _cache = IsolatedCache::new();
    assert!(extract_cache_put("https://r.example", "BODY A", "", None, None));
    // A stale writer holding old content must not pair its URL with B's body.
    extract_cache_record_final_url("https://r.example", "https://allowed-a.example/", "STALE", None, None);
    let hit = extract_cache_get("https://r.example", None, None).unwrap();
    assert_eq!(hit.final_url, "https://r.example");
    // The matching writer pairs correctly.
    extract_cache_record_final_url("https://r.example", "https://origin-b.example/", "BODY A", None, None);
    let hit = extract_cache_get("https://r.example", None, None).unwrap();
    assert_eq!(hit.final_url, "https://origin-b.example/");
}

#[test]
fn crlf_page_round_trips_through_the_cache() {
    let _cache = IsolatedCache::new();
    let body = "line one\r\nline two\r\n";
    assert!(extract_cache_put("https://crlf.example/p", body, "", None, None));
    let hit = extract_cache_get("https://crlf.example/p", None, None).unwrap();
    assert!(hit.cached);
    assert_eq!(content_sha(body), content_sha(&hit.content));
}
