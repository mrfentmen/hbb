//! Parity oracles for the truncate-and-store web_extract path.
//!
//! Mirrors upstream tests/tools/test_web_tools_truncate.py @ a6d60ed.
//! The provider-dispatch half of `TestEndToEnd` (FakeProvider through
//! `web_extract_tool`) is deferred: `tools/web_tools.py` dispatch is not
//! ported yet. The truncation half is covered here through `truncate_results`
//! with the same assertions (TRUNCATED marker, stored-file footer, verbatim
//! head/tail rows).

use hermes_tools::web_tools_truncate::{
    binary_payload_kind, clamp_or_default, clear_web_config_loader, convert_base64_images_to_links,
    effective_char_limit, get_extract_char_limit, set_web_config_loader, store_full_text,
    trim_results, truncate_results, truncate_with_footer, DebugCallData, DEFAULT_EXTRACT_CHAR_LIMIT,
};
use serde_json::{json, Value};

static TEST_SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

static TEST_LOADER: std::sync::Mutex<Option<&'static (dyn Fn() -> Option<Value> + Send + Sync)>> =
    std::sync::Mutex::new(None);

fn test_loader_thunk() -> Option<Value> {
    TEST_LOADER.lock().unwrap().and_then(|f| f())
}

fn with_loader<F: FnOnce()>(loader: impl Fn() -> Option<Value> + Send + Sync + 'static, f: F) {
    let _guard = TEST_SERIAL.lock().unwrap();
    clear_web_config_loader();
    *TEST_LOADER.lock().unwrap() = Some(Box::leak(Box::new(loader)));
    set_web_config_loader(test_loader_thunk);
    f();
    clear_web_config_loader();
    *TEST_LOADER.lock().unwrap() = None;
}

struct HomeGuard {
    previous: Option<String>,
}

impl HomeGuard {
    fn point_at_temp() -> (tempfile::TempDir, HomeGuard) {
        let td = tempfile::TempDir::new().unwrap();
        let home = td.path().join(".hermes");
        let previous = std::env::var("HERMES_HOME").ok();
        unsafe { std::env::set_var("HERMES_HOME", &home) };
        (td, HomeGuard { previous })
    }
}

impl Drop for HomeGuard {
    fn drop(&mut self) {
        match &self.previous {
            Some(prev) => unsafe { std::env::set_var("HERMES_HOME", prev) },
            None => unsafe { std::env::remove_var("HERMES_HOME") },
        }
    }
}

// ── image conversion ─────────────────────────────────────────────────────

#[test]
fn markdown_base64_image_keeps_alt_drops_blob() {
    let blob = "A".repeat(5000);
    let text = format!("before ![a cat]( data:image/png;base64,{blob}) after");
    let out = convert_base64_images_to_links(&text);
    assert!(out.contains("[IMAGE: a cat]"), "alt kept: {out}");
    assert!(!out.contains("base64"), "blob gone: {out}");
    assert!(!out.contains(&blob), "blob gone");
    assert!(out.contains("before") && out.contains("after"));
}

#[test]
fn bare_and_parenthesised_base64_become_placeholder() {
    let blob = "Z".repeat(3000);
    assert_eq!(
        convert_base64_images_to_links(&format!("data:image/gif;base64,{blob}")),
        "[IMAGE]"
    );
    assert_eq!(
        convert_base64_images_to_links(&format!("(data:image/gif;base64,{blob})")),
        "[IMAGE]"
    );
}

#[test]
fn real_markdown_image_link_is_untouched() {
    let text = "see ![cat](https://example.com/cat.png) here";
    assert_eq!(convert_base64_images_to_links(text), text);
}

// ── truncation ───────────────────────────────────────────────────────────

#[test]
fn short_content_returned_whole() {
    let content = "# Title\n\nshort body\n";
    let (out, truncated) = truncate_with_footer(content, "https://e.com", 15_000);
    assert_eq!(out, content);
    assert!(!truncated);
}

#[test]
fn truncation_stores_full_text_readable() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let (_td, _home) = HomeGuard::point_at_temp();
    let mut body = String::from("UNIQUE_MIDDLE_MARKER\n");
    for i in 0..5000 {
        body.push_str(&format!("row {i}\n"));
    }
    let (out, truncated) = truncate_with_footer(&body, "https://example.com/doc", 3000);
    assert!(truncated);
    let line = out
        .lines()
        .find(|ln| ln.contains("Full text saved to:"))
        .expect("footer names stored file");
    let stored_path = line.split("Full text saved to:", 1).nth(1).unwrap().trim();
    assert!(std::path::Path::new(stored_path).exists(), "stored file exists");
    let full = std::fs::read_to_string(stored_path).unwrap();
    assert!(full.contains("UNIQUE_MIDDLE_MARKER"));
    assert!(full.contains("row 2500"), "omitted middle is in stored file");
}

// ── char-limit config ────────────────────────────────────────────────────

#[test]
fn default_when_unset() {
    with_loader(|| Some(json!({})), || {
        assert_eq!(get_extract_char_limit(), DEFAULT_EXTRACT_CHAR_LIMIT);
    });
}

#[test]
fn bad_value_falls_back() {
    with_loader(
        || Some(json!({"extract_char_limit": "nope"})),
        || {
            assert_eq!(get_extract_char_limit(), DEFAULT_EXTRACT_CHAR_LIMIT);
        },
    );
}

#[test]
fn explicit_value_is_clamped_to_floor_and_ceiling() {
    assert_eq!(clamp_or_default(Some(&json!(1))), 2000);
    assert_eq!(clamp_or_default(Some(&json!(9_999_999))), 500_000);
    assert_eq!(clamp_or_default(Some(&json!(5000))), 5000);
    assert_eq!(clamp_or_default(None), DEFAULT_EXTRACT_CHAR_LIMIT);
    assert_eq!(effective_char_limit(Some(&json!("nope"))), DEFAULT_EXTRACT_CHAR_LIMIT);
}

// ── truncate_results ─────────────────────────────────────────────────────

#[test]
fn large_page_truncates_with_verbatim_head_and_tail() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let (_td, _home) = HomeGuard::point_at_temp();
    let big = (0..3000)
        .map(|i| format!("para {i} {}", "y".repeat(80)))
        .collect::<Vec<_>>()
        .join("\n");
    let mut results = vec![json!({
        "url": "https://example.com/big",
        "title": "Big Page",
        "content": big,
        "raw_content": big,
    })];
    let mut debug = DebugCallData::default();
    truncate_results(&mut results, 5000, &mut debug);
    let content = results[0].get("content").and_then(Value::as_str).unwrap();
    assert!(content.contains("[TRUNCATED]"));
    assert!(content.contains("Full text saved to:"));
    assert!(content.contains("para 0 "));
    assert!(content.contains("para 2999 "));
    assert_eq!(debug.pages_truncated, 1);
    assert_eq!(debug.truncation_metrics.len(), 1);
}

#[test]
fn binary_payload_is_refused_but_prose_with_short_signature_prefix_passes() {
    let mut results = vec![
        json!({"url": "u", "raw_content": format!("SQLite format 3\x10\x01{}", "x".repeat(5000))}),
        json!({"url": "z", "raw_content": format!("PK\x03\x04{}", "y".repeat(50))}),
        json!({"url": "v", "raw_content": "BMW reviews are fine"}),
        json!({"url": "w", "raw_content": "# hi"}),
    ];
    let mut debug = DebugCallData::default();
    truncate_results(&mut results, 5000, &mut debug);
    assert_eq!(results[0].get("content").and_then(Value::as_str).unwrap(), "");
    assert!(
        results[0]
            .get("error")
            .and_then(Value::as_str)
            .unwrap()
            .contains("SQLite database")
    );
    assert_eq!(results[1].get("content").and_then(Value::as_str).unwrap(), "");
    assert!(
        results[1]
            .get("error")
            .and_then(Value::as_str)
            .unwrap()
            .contains("ZIP archive")
    );
    assert_eq!(
        results[2].get("content").and_then(Value::as_str).unwrap(),
        "BMW reviews are fine"
    );
    assert_eq!(
        results[3].get("content").and_then(Value::as_str).unwrap(),
        "# hi"
    );
    // Prose pages are not binary: the helper itself returns "" for them.
    assert_eq!(binary_payload_kind("BMW reviews are fine"), "");
    assert_eq!(binary_payload_kind("# hi"), "");
}

#[test]
fn origin_error_page_keeps_its_error_and_stays_inside_the_budget() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let (_td, _home) = HomeGuard::point_at_temp();
    let body = (0..4000).map(|i| format!("error page line {i}")).collect::<Vec<_>>().join("\n");
    let mut results = vec![json!({
        "url": "https://example.com/forbidden",
        "content": body,
        "raw_content": body,
        "error": "HTTP 403 from origin: Forbidden",
    })];
    let mut debug = DebugCallData::default();
    truncate_results(&mut results, 2000, &mut debug);
    assert_eq!(
        results[0].get("error").and_then(Value::as_str).unwrap(),
        "HTTP 403 from origin: Forbidden"
    );
    let content = results[0].get("content").and_then(Value::as_str).unwrap();
    assert!(content.contains("error page line 0"));
    assert!(content.chars().count() < body.chars().count() / 4);
}

// ── trim ─────────────────────────────────────────────────────────────────

#[test]
fn trim_keeps_only_documented_keys() {
    let trimmed = trim_results(vec![json!({
        "url": "u", "title": "t", "content": "c", "error": null,
        "raw_content": "drop me", "metadata": {"a": 1},
        "blocked_by_policy": true,
    })]);
    assert_eq!(trimmed.len(), 1);
    let obj = trimmed[0].as_object().unwrap();
    assert_eq!(obj.get("url").and_then(Value::as_str).unwrap(), "u");
    assert_eq!(obj.get("blocked_by_policy"), Some(&json!(true)));
    assert!(!obj.contains_key("raw_content"));
    assert!(!obj.contains_key("metadata"));
}

// ── store ────────────────────────────────────────────────────────────────

#[test]
fn stored_copy_is_capped_with_a_note() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let (_td, _home) = HomeGuard::point_at_temp();
    let big = "x".repeat(2_000_010);
    let path = store_full_text("https://example.com/huge", &big).expect("stored");
    let stored = std::fs::read_to_string(&path).unwrap();
    assert!(stored.contains("stored copy truncated at 2,000,000 chars"));
}
