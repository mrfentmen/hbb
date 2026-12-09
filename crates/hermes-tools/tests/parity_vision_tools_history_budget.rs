//! Parity oracles for tools/vision_tools_history_budget.rs.
//!
//! Mirrors tests/tools/test_vision_history_budget.py @ a6d60ed (upstream
//! invariants for #112095 native-embed history budgets and #76411 native-turn
//! dedupe). Upstream drives the full `_vision_analyze_native` image pipeline
//! (PIL encode/resize); that vision pipeline is unported, so these oracles pin
//! the budget module directly: the same caps, counters, clamps, keying, and
//! turn-dedupe contracts the image tests assert through.
//!
//! Config seam: upstream patches `hermes_cli.config.load_config`; the Rust
//! port exposes `set_config_loader` (see module docs). Delegation/session
//! seams: upstream `delegated_child_context` + `HERMES_SESSION_ID` env; the
//! port uses per-thread overrides with the same env fallback.

use hermes_tools::vision_tools_history_budget as budget;
use serde_json::{json, Value};

static TEST_SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

static TEST_LOADER: std::sync::Mutex<Option<&'static (dyn Fn() -> Option<Value> + Send + Sync)>> =
    std::sync::Mutex::new(None);

fn test_loader_thunk() -> Option<Value> {
    TEST_LOADER.lock().unwrap().as_ref().and_then(|f| f())
}

fn install_loader(loader: impl Fn() -> Option<Value> + Send + Sync + 'static) {
    *TEST_LOADER.lock().unwrap() = Some(Box::leak(Box::new(loader)));
    budget::set_config_loader(test_loader_thunk);
}

fn reset_state() {
    budget::clear_repeat_counts();
    budget::clear_config_loader();
    *TEST_LOADER.lock().unwrap() = None;
    budget::set_session_id_override(None);
    budget::set_delegated_child_override(None);
    budget::clear_native_turn_images();
}

fn set_context(delegated: bool, session: &str) {
    budget::set_delegated_child_override(Some(delegated));
    budget::set_session_id_override(Some(session.to_string()));
}

fn refusal_payload(s: &str) -> Value {
    serde_json::from_str(s).expect("refusal must be JSON")
}

// ── Constants ─────────────────────────────────────────────────────────────

#[test]
fn documented_constants_match_upstream() {
    let _guard = TEST_SERIAL.lock().unwrap();
    assert_eq!(budget::DEFAULT_EMBED_TARGET_BYTES, 256 * 1024);
    assert_eq!(budget::MIN_EMBED_TARGET_BYTES, 64 * 1024);
    assert_eq!(budget::MAX_EMBED_TARGET_BYTES, 4 * 1024 * 1024);
    assert_eq!(budget::SUBAGENT_REPEAT_CAP, 3);
    assert_eq!(budget::REPEAT_COUNTS_MAX_KEYS, 4096);
}

// ── resolve_embed_target_bytes ────────────────────────────────────────────

#[test]
fn embed_target_defaults_without_loader() {
    let _guard = TEST_SERIAL.lock().unwrap();
    reset_state();
    assert_eq!(
        budget::resolve_embed_target_bytes(),
        budget::DEFAULT_EMBED_TARGET_BYTES
    );
    reset_state();
}

#[test]
fn embed_target_follows_configured_budget() {
    let _guard = TEST_SERIAL.lock().unwrap();
    reset_state();
    install_loader(|| Some(json!({"vision": {"embed_target_bytes": 65536}})));
    assert_eq!(budget::resolve_embed_target_bytes(), 65536);
    budget::clear_config_loader();
    *TEST_LOADER.lock().unwrap() = None;
    reset_state();
}

#[test]
fn embed_target_bad_or_extreme_values_clamped_to_safe_range() {
    let _guard = TEST_SERIAL.lock().unwrap();
    // (config value, expected) — mirrors upstream parametrize:
    // "not-a-number" -> default, "true" (bool) -> default, 1 -> MIN,
    // 64 MiB -> MAX.
    let cases: Vec<(Value, usize)> = vec![
        (json!("not-a-number"), budget::DEFAULT_EMBED_TARGET_BYTES),
        (json!(true), budget::DEFAULT_EMBED_TARGET_BYTES),
        (json!(false), budget::DEFAULT_EMBED_TARGET_BYTES),
        (json!(1), budget::MIN_EMBED_TARGET_BYTES),
        (json!(-100), budget::MIN_EMBED_TARGET_BYTES),
        (
            json!(64 * 1024 * 1024),
            budget::MAX_EMBED_TARGET_BYTES,
        ),
        (Value::Null, budget::DEFAULT_EMBED_TARGET_BYTES),
        (json!([]), budget::DEFAULT_EMBED_TARGET_BYTES),
        (json!({}), budget::DEFAULT_EMBED_TARGET_BYTES),
        (json!("65536"), 65536),
        (json!(1.9), budget::MIN_EMBED_TARGET_BYTES),
    ];
    for (raw, expected) in cases {
        reset_state();
        install_loader(move || Some(json!({"vision": {"embed_target_bytes": raw.clone()}})));
        assert_eq!(budget::resolve_embed_target_bytes(), expected);
        budget::clear_config_loader();
        *TEST_LOADER.lock().unwrap() = None;
    }
    reset_state();
}

// ── resolve_repeat_cap ────────────────────────────────────────────────────

#[test]
fn repeat_cap_main_unlimited_delegated_capped_by_default() {
    let _guard = TEST_SERIAL.lock().unwrap();
    reset_state();
    set_context(false, "main");
    assert_eq!(budget::resolve_repeat_cap(), 0);
    set_context(true, "child");
    assert_eq!(budget::resolve_repeat_cap(), budget::SUBAGENT_REPEAT_CAP);
    reset_state();
}

#[test]
fn repeat_cap_explicit_value_applies_everywhere() {
    let _guard = TEST_SERIAL.lock().unwrap();
    reset_state();
    install_loader(|| Some(json!({"vision": {"max_calls_per_image": 1}})));
    set_context(false, "main");
    assert_eq!(budget::resolve_repeat_cap(), 1);
    set_context(true, "child");
    assert_eq!(budget::resolve_repeat_cap(), 1);
    budget::clear_config_loader();
    *TEST_LOADER.lock().unwrap() = None;
    reset_state();
}

#[test]
fn repeat_cap_empty_bool_and_bad_fall_through_to_delegation_default() {
    let _guard = TEST_SERIAL.lock().unwrap();
    for raw in [json!(""), json!(true), json!("nope"), json!([]), Value::Null] {
        reset_state();
        install_loader(move || Some(json!({"vision": {"max_calls_per_image": raw.clone()}})));
        set_context(false, "main");
        assert_eq!(budget::resolve_repeat_cap(), 0);
        set_context(true, "child");
        assert_eq!(budget::resolve_repeat_cap(), budget::SUBAGENT_REPEAT_CAP);
        budget::clear_config_loader();
        *TEST_LOADER.lock().unwrap() = None;
    }
    reset_state();
}

#[test]
fn repeat_cap_negative_clamps_to_zero() {
    let _guard = TEST_SERIAL.lock().unwrap();
    reset_state();
    install_loader(|| Some(json!({"vision": {"max_calls_per_image": -5}})));
    set_context(true, "child");
    assert_eq!(budget::resolve_repeat_cap(), 0);
    budget::clear_config_loader();
    *TEST_LOADER.lock().unwrap() = None;
    reset_state();
}

// ── image_key ─────────────────────────────────────────────────────────────

#[test]
fn image_key_data_url_hashes_stably() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let a = budget::image_key("data:image/png;base64,AAAA");
    let b = budget::image_key("data:image/png;base64,AAAA");
    let c = budget::image_key("data:image/png;base64,BBBB");
    assert!(a.starts_with("data:"));
    assert_eq!(a.len(), "data:".len() + 32);
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn image_key_url_drops_fragment() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let a = budget::image_key("https://example.com/img.png#frag");
    let b = budget::image_key("https://example.com/img.png");
    assert_eq!(a, b);
    assert!(a.starts_with("url:"));
    assert_ne!(
        a,
        budget::image_key("https://example.com/other.png")
    );
}

#[test]
fn image_key_file_strips_scheme_and_is_stable() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let dir = tempfile::tempdir().expect("tempdir");
    let p = dir.path().join("shot.png");
    std::fs::write(&p, b"").expect("write");
    let s = p.to_string_lossy().to_string();
    let a = budget::image_key(&s);
    let b = budget::image_key(&format!("file://{s}"));
    assert_eq!(a, b);
    assert!(a.starts_with("file:"));
    let other = budget::image_key(&dir.path().join("other.png").to_string_lossy());
    assert_ne!(a, other);
}

// ── repeat_refusal / record / release ─────────────────────────────────────

#[test]
fn delegated_subagent_refused_after_three_loads_of_one_image() {
    let _guard = TEST_SERIAL.lock().unwrap();
    reset_state();
    set_context(true, "child-session");
    let dir = tempfile::tempdir().expect("tempdir");
    let shot = dir.path().join("shot.png").to_string_lossy().to_string();
    let other = dir.path().join("other.png").to_string_lossy().to_string();
    // Full loads and region crops share one counter: the key ignores region,
    // so three reservations succeed here.
    assert!(budget::repeat_refusal(&shot).is_none());
    assert!(budget::repeat_refusal(&shot).is_none());
    assert!(budget::repeat_refusal(&shot).is_none());
    let refused = budget::repeat_refusal(&shot).expect("fourth load must refuse");
    let payload = refusal_payload(&refused);
    assert_eq!(payload["success"], json!(false));
    let err = payload["error"].as_str().expect("error text");
    assert!(err.contains("already been loaded"), "got: {err}");
    assert!(err.contains("max_calls_per_image"), "got: {err}");
    // A different image in the same session is not affected.
    assert!(budget::repeat_refusal(&other).is_none());
    assert_eq!(budget::get_repeat_count("child-session", &shot), 3);
    reset_state();
}

#[test]
fn parallel_batch_on_one_image_cannot_overshoot_the_cap() {
    let _guard = TEST_SERIAL.lock().unwrap();
    reset_state();
    let dir = tempfile::tempdir().expect("tempdir");
    let shot = dir.path().join("shot.png").to_string_lossy().to_string();
    let results: std::sync::Mutex<Vec<Option<bool>>> =
        std::sync::Mutex::new(vec![None; 6]);
    std::thread::scope(|s| {
        for i in 0..6 {
            let shot = shot.clone();
            let results = &results;
            s.spawn(move || {
                set_context(true, "child-parallel");
                let ok = budget::repeat_refusal(&shot).is_none();
                results.lock().unwrap()[i] = Some(ok);
                budget::set_session_id_override(None);
                budget::set_delegated_child_override(None);
            });
        }
    });
    let results = results.lock().unwrap();
    let embeds = results.iter().filter(|r| **r == Some(true)).count();
    assert_eq!(embeds, 3);
    assert_eq!(budget::get_repeat_count("child-parallel", &shot), 3);
    reset_state();
}

#[test]
fn failed_embed_releases_its_reserved_slot() {
    let _guard = TEST_SERIAL.lock().unwrap();
    reset_state();
    set_context(true, "child-release");
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("missing.png").to_string_lossy().to_string();
    let shot = dir.path().join("shot.png").to_string_lossy().to_string();
    // A refused/failed load (missing file) must not burn one of the three slots.
    for _ in 0..3 {
        assert!(budget::repeat_refusal(&missing).is_none());
        budget::release_embed(&missing);
    }
    assert_eq!(budget::get_repeat_count("child-release", &missing), 0);
    assert_eq!(budget::repeat_counts_len(), 0);
    for _ in 0..3 {
        assert!(budget::repeat_refusal(&shot).is_none());
    }
    assert!(budget::repeat_refusal(&shot).is_some());
    reset_state();
}

#[test]
fn main_agent_unlimited_unless_configured() {
    let _guard = TEST_SERIAL.lock().unwrap();
    reset_state();
    set_context(false, "main");
    let dir = tempfile::tempdir().expect("tempdir");
    let shot = dir.path().join("shot.png").to_string_lossy().to_string();
    for _ in 0..5 {
        assert!(budget::repeat_refusal(&shot).is_none());
    }
    // Uncapped sessions never record: the counter stays empty.
    assert_eq!(budget::repeat_counts_len(), 0);

    install_loader(|| Some(json!({"vision": {"max_calls_per_image": 1}})));
    budget::clear_repeat_counts();
    assert!(budget::repeat_refusal(&shot).is_none());
    assert!(budget::repeat_refusal(&shot).is_some());
    budget::clear_config_loader();
    *TEST_LOADER.lock().unwrap() = None;
    reset_state();
}

// ── native_turn_duplicate ─────────────────────────────────────────────────

fn native_parts(caption: &str, attached_path: &str, with_image_url: bool) -> Vec<Value> {
    let mut parts = vec![json!({
        "type": "text",
        "text": format!("{caption}\n\n[Image attached at: {attached_path}]"),
    })];
    if with_image_url {
        parts.push(json!({
            "type": "image_url",
            "image_url": {"url": "data:image/png;base64,AAAA"},
        }));
    }
    parts
}

#[test]
fn same_image_in_active_turn_returns_text_not_second_embed() {
    let _guard = TEST_SERIAL.lock().unwrap();
    reset_state();
    let dir = tempfile::tempdir().expect("tempdir");
    let same = dir.path().join("same.png").to_string_lossy().to_string();
    let other = dir.path().join("other.png").to_string_lossy().to_string();
    std::fs::write(dir.path().join("same.png"), b"").expect("write");
    let parts = native_parts("look", &same, true);
    let _scope = budget::native_turn_images(&parts);
    let result = budget::native_turn_duplicate(&same, None).expect("duplicate must return text");
    let payload: Value = serde_json::from_str(&result).expect("JSON");
    assert_eq!(payload["already_in_context"], json!(true));
    // New detail (a crop) and a different file still embed.
    assert!(budget::native_turn_duplicate(&same, Some(&json!([0, 0, 8, 8]))).is_none());
    assert!(budget::native_turn_duplicate(&other, None).is_none());
    reset_state();
}

#[test]
fn turn_scope_ends_after_guard_and_empty_parts_never_duplicate() {
    let _guard = TEST_SERIAL.lock().unwrap();
    reset_state();
    let dir = tempfile::tempdir().expect("tempdir");
    let same = dir.path().join("same.png").to_string_lossy().to_string();
    std::fs::write(dir.path().join("same.png"), b"").expect("write");
    let parts = native_parts("look", &same, true);
    {
        let _scope = budget::native_turn_images(&parts);
        assert!(budget::native_turn_duplicate(&same, None).is_some());
    }
    // The scope ended with the turn: a later load embeds again.
    assert!(budget::native_turn_duplicate(&same, None).is_none());
    // Parts without an image_url member carry no native scope.
    let text_only = vec![json!({"type": "text", "text": format!("[Image attached at: {same}]")})];
    let _scope = budget::native_turn_images(&text_only);
    assert!(budget::native_turn_duplicate(&same, None).is_none());
    reset_state();
}
