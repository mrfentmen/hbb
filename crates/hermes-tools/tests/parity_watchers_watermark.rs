//! Upstream-derived parity for the watcher watermark helper.
//!
//! Mirrors `optional-skills/devops/watchers/scripts/_watermark.py` @ a6d60ed
//! (no dedicated upstream test file; cases derive from the module contract
//! docstring plus its use in `watch_github.py`, `watch_http_json.py`, and
//! `watch_rss.py`: `filter_new(items, id_key=...)` and
//! `format_items_as_markdown(..., body_key=...)`).
//! Tier: `unit`.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{json, Value};

use hermes_tools::watchers_watermark::{
    format_items_as_markdown, state_dir, Watermark,
};

/// Serializes env-mutating tests: `WATCHER_STATE_DIR`/`HERMES_HOME` are
/// process-global, so parallel threads would cross-contaminate layouts.
static ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard {
    key: &'static str,
    old: Option<String>,
}

impl EnvGuard {
    fn set(key: &'static str, value: &Path) -> Self {
        let old = std::env::var(key).ok();
        std::env::set_var(key, value);
        Self { key, old }
    }

    fn remove(key: &'static str) -> Self {
        let old = std::env::var(key).ok();
        std::env::remove_var(key);
        Self { key, old }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match &self.old {
            Some(v) => std::env::set_var(self.key, v),
            None => std::env::remove_var(self.key),
        }
    }
}

fn tmp_state_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "wm_{label}_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn item(id: &str, title: &str) -> Value {
    json!({"id": id, "title": title, "url": format!("https://example.com/{id}")})
}

// ── name validation (upstream lines 43-47) ───────────────────────────────

#[test]
fn rejects_bad_names() {
    for bad in ["", "has space", "a/b", "a.json", "---", "___", "a:b"] {
        let err = Watermark::new(bad, 500).expect_err("must reject");
        assert!(err.contains("alphanumeric"), "{bad}: {err}");
    }
    for good in ["feed", "my-feed", "my_feed", "a1-_b2"] {
        assert!(Watermark::new(good, 500).is_ok(), "{good}");
    }
    // Load validates too (upstream `load` builds via the constructor).
    assert!(Watermark::load("bad name", 500).is_err());
}

// ── state dir (upstream lines 30-37) ─────────────────────────────────────

#[test]
fn state_dir_override_and_default() {
    let _guard = ENV_LOCK.lock().unwrap();
    let dir = tmp_state_dir("override");
    let _env = EnvGuard::set("WATCHER_STATE_DIR", &dir);
    assert_eq!(state_dir(), dir);
    drop(_env);

    let home = tmp_state_dir("home");
    let _w = EnvGuard::remove("WATCHER_STATE_DIR");
    let _h = EnvGuard::set("HERMES_HOME", &home);
    assert_eq!(state_dir(), home.join("watcher-state"));

    drop(_h);
    drop(_w);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&home);
}

// ── first-run baseline (contract docstring) ───────────────────────────────

#[test]
fn first_run_records_but_emits_nothing() {
    let _guard = ENV_LOCK.lock().unwrap();
    let dir = tmp_state_dir("firstrun");
    let _env = EnvGuard::set("WATCHER_STATE_DIR", &dir);

    let mut wm = Watermark::load("feed", 500).unwrap();
    assert!(wm.is_first_run());
    assert!(wm.seen().is_empty());
    assert_eq!(wm.name(), "feed");
    assert_eq!(wm.max_seen(), 500);
    assert_eq!(
        wm.path().file_name().and_then(|n| n.to_str()),
        Some("feed.json")
    );

    let batch = vec![item("a", "A"), item("b", "B")];
    assert!(wm.filter_new(&batch, "id").is_empty());
    assert!(!wm.is_first_run());
    let mut seen = wm.seen();
    seen.sort();
    assert_eq!(seen, vec!["a".to_string(), "b".to_string()]);

    wm.save().unwrap();
    // No stray tmp sibling left behind.
    assert!(!dir.join("feed").with_extension("tmp").exists());

    // Reload: baseline persists, only unseen items emit.
    let mut wm2 = Watermark::load("feed", 500).unwrap();
    assert!(!wm2.is_first_run());
    let batch2 = vec![item("b", "B"), item("c", "C")];
    let fresh = wm2.filter_new(&batch2, "id");
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].get("id").and_then(Value::as_str), Some("c"));

    drop(_env);
    let _ = std::fs::remove_dir_all(&dir);
}

// ── id edge cases (upstream lines 88-98) ──────────────────────────────────

#[test]
fn skips_missing_and_null_ids_and_dedups_batch() {
    let _guard = ENV_LOCK.lock().unwrap();
    let dir = tmp_state_dir("ids");
    let _env = EnvGuard::set("WATCHER_STATE_DIR", &dir);

    let mut wm = Watermark::load("ids", 500).unwrap();
    // Prime the baseline so the second batch emits.
    assert!(wm.filter_new(&[item("x", "X")], "id").is_empty());

    let batch = vec![
        json!({"title": "no id"}),
        json!({"id": Value::Null, "title": "null id"}),
        json!({"id": "x", "title": "old"}),
        json!({"id": "y", "title": "new"}),
    ];
    let fresh = wm.filter_new(&batch, "id");
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].get("title").and_then(Value::as_str), Some("new"));

    // Numeric ids stringify like Python str().
    let mut wm2 = Watermark::load("nums", 500).unwrap();
    assert!(wm2.filter_new(&[json!({"id": 7})], "id").is_empty());
    assert_eq!(wm2.seen(), vec!["7".to_string()]);
    let fresh = wm2.filter_new(&[json!({"id": 7}), json!({"id": 8})], "id");
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].get("id").and_then(Value::as_i64), Some(8));

    drop(_env);
    let _ = std::fs::remove_dir_all(&dir);
}

// ── bound (upstream lines 100-102) ────────────────────────────────────────

#[test]
fn keeps_at_most_max_seen() {
    let _guard = ENV_LOCK.lock().unwrap();
    let dir = tmp_state_dir("bound");
    let _env = EnvGuard::set("WATCHER_STATE_DIR", &dir);

    let mut wm = Watermark::load("bound", 3).unwrap();
    assert!(wm.filter_new(&[item("a", "A"), item("b", "B")], "id").is_empty());
    wm.filter_new(&[item("c", "C"), item("d", "D"), item("e", "E")], "id");
    let seen = wm.seen();
    assert_eq!(seen.len(), 3);
    assert_eq!(
        seen,
        vec!["c".to_string(), "d".to_string(), "e".to_string()]
    );

    drop(_env);
    let _ = std::fs::remove_dir_all(&dir);
}

// ── corrupt state (upstream lines 61-63) ──────────────────────────────────

#[test]
fn corrupt_state_starts_over_without_crashing() {
    let _guard = ENV_LOCK.lock().unwrap();
    let dir = tmp_state_dir("corrupt");
    let _env = EnvGuard::set("WATCHER_STATE_DIR", &dir);

    std::fs::write(dir.join("bad.json"), "{not json").unwrap();
    let wm = Watermark::load("bad", 500).unwrap();
    assert!(wm.is_first_run());
    assert!(wm.seen().is_empty());

    std::fs::write(dir.join("bad.json"), "[1,2]").unwrap();
    let wm = Watermark::load("bad", 500).unwrap();
    assert!(wm.is_first_run());

    drop(_env);
    let _ = std::fs::remove_dir_all(&dir);
}

// ── save shape (upstream lines 107-114) ───────────────────────────────────

#[test]
fn save_writes_sorted_json_atomically() {
    let _guard = ENV_LOCK.lock().unwrap();
    let dir = tmp_state_dir("shape");
    let _env = EnvGuard::set("WATCHER_STATE_DIR", &dir);

    let mut wm = Watermark::load("shape", 500).unwrap();
    wm.filter_new(&[item("b", "B"), item("a", "A")], "id");
    wm.save().unwrap();
    let text = std::fs::read_to_string(dir.join("shape.json")).unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value.get("first_run").and_then(Value::as_bool), Some(false));
    // Keys sorted (first_run before seen_ids), indent parseable.
    let first = text.find("first_run").unwrap();
    let seen = text.find("seen_ids").unwrap();
    assert!(first < seen);

    drop(_env);
    let _ = std::fs::remove_dir_all(&dir);
}

// ── markdown (upstream lines 117-148) ─────────────────────────────────────

#[test]
fn markdown_empty_and_basic_shapes() {
    assert_eq!(
        format_items_as_markdown(&[], "title", "url", None, 500),
        ""
    );
    let items = vec![
        json!({"title": "Hello", "url": "https://example.com/1"}),
        json!({"title": "No link"}),
        json!({"url": "https://example.com/3"}),
    ];
    let out = format_items_as_markdown(&items, "title", "url", None, 500);
    assert!(out.contains("## Hello"));
    assert!(out.contains("https://example.com/1"));
    assert!(out.contains("## No link"));
    assert!(out.contains("## (no title)"));
    assert!(out.ends_with('\n'));
    assert!(!out.ends_with("\n\n"));
}

#[test]
fn markdown_body_and_truncation() {
    let long = "x".repeat(600);
    let items = vec![json!({
        "title": "  Spaced  ",
        "url": "  https://example.com/a  ",
        "body": long,
    })];
    let out = format_items_as_markdown(&items, "title", "url", Some("body"), 500);
    assert!(out.contains("## Spaced"));
    assert!(out.contains("https://example.com/a"));
    assert!(out.contains('…'));
    assert!(!out.contains(&"x".repeat(600)));

    // body_key None omits bodies; alternate keys honored.
    let items = vec![json!({"name": "N", "link": "https://e.com", "summary": "S"})];
    let out = format_items_as_markdown(&items, "name", "link", Some("summary"), 500);
    assert!(out.contains("## N"));
    assert!(out.contains("https://e.com"));
    assert!(out.contains('S'));
    let out = format_items_as_markdown(&items, "name", "link", None, 500);
    assert!(!out.contains('S'));
}
