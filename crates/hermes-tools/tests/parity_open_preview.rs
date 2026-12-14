//! Parity tests for `tools/open_preview_tool.py` @ a6d60ed, mirroring
//! upstream `tests/tools/test_open_preview_tool.py` plus source-derived
//! normalization cases (the `_normalize_target` grammar has no dedicated
//! upstream test file — gap noted in the ledger).

use serde_json::Value;

use hermes_tools::desktop_ui;
use hermes_tools::open_preview_tool::{
    is_existing_directory, local_fs_path, normalize_target, open_preview_tool,
    register_open_preview,
};

// One lock per binary; every test in this file takes it, standing in for the
// upstream autouse `_reset_emitter` fixture (each test controls the emitter;
// never leak one across tests).
static EMITTER_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn with_emitter_reset<F: FnOnce()>(f: F) {
    let _guard = EMITTER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    desktop_ui::set_emitter(None);
    f();
    desktop_ui::set_emitter(None);
}

#[test]
fn lives_in_the_gui_surface_toolset() {
    // Reaches a desktop client on ANY backend, including one with no
    // HERMES_DESKTOP in its environment (URL / cloud gateways).
    with_emitter_reset(|| {
        unsafe { std::env::remove_var("HERMES_DESKTOP") };
        register_open_preview();
        let entry = hermes_tools::registry::registry().get_entry("open_preview");
        let entry = entry.expect("open_preview registered");
        assert_eq!(entry.toolset, "desktop_ui");
        assert!(entry.check_fn.is_none());
    });
}

#[test]
fn emitter_failure_is_reported() {
    with_emitter_reset(|| {
        desktop_ui::set_emitter(Some(Box::new(|_, _, _| panic!("no window"))));
        let result = open_preview_tool("https://x.example", "");
        let parsed: Value = serde_json::from_str(&result).unwrap();
        assert!(
            parsed["error"].as_str().unwrap().contains("no window"),
            "{result}"
        );
    });
}

#[test]
fn no_emitter_means_desktop_only() {
    with_emitter_reset(|| {
        let result = open_preview_tool("https://x.example", "");
        let parsed: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(
            parsed["error"],
            "The preview pane is only available in the Hermes desktop app."
        );
    });
}

#[test]
fn success_payload_round_trips_target_and_label() {
    with_emitter_reset(|| {
        let sent = std::sync::Arc::new(std::sync::Mutex::new(None));
        let sink = sent.clone();
        desktop_ui::set_emitter(Some(Box::new(move |sid, event, payload| {
            *sink.lock().unwrap() = Some((sid, event, payload));
        })));
        let result = open_preview_tool("https://x.example", "Docs");
        let parsed: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["success"], true);
        assert_eq!(parsed["url"], "https://x.example");
        assert_eq!(parsed["label"], "Docs");
        let emitted = sent.lock().unwrap().clone().unwrap();
        assert_eq!(emitted.1, "preview.open");
        assert_eq!(emitted.2["url"], "https://x.example");
        assert_eq!(emitted.2["label"], "Docs");
    });
}

#[test]
fn missing_url_yields_the_required_error() {
    with_emitter_reset(|| {
        let result = open_preview_tool("", "");
        let parsed: Value = serde_json::from_str(&result).unwrap();
        assert!(
            parsed["error"]
                .as_str()
                .unwrap()
                .starts_with("url is required"),
            "{result}"
        );
    });
}

#[test]
fn normalize_target_coaxes_bare_hosts() {
    // Bare domains gain https, localhost hosts gain http.
    assert_eq!(normalize_target("www.cnn.com"), "https://www.cnn.com");
    assert_eq!(normalize_target("localhost:3000"), "http://localhost:3000");
    assert_eq!(
        normalize_target("127.0.0.1:8080/app"),
        "http://127.0.0.1:8080/app"
    );
    assert_eq!(normalize_target("0.0.0.0"), "http://0.0.0.0");
    assert_eq!(normalize_target("[::1]:5173"), "http://[::1]:5173");
    // Case-insensitive host grammar.
    assert_eq!(normalize_target("LOCALHOST:3000"), "http://LOCALHOST:3000");
    assert_eq!(
        normalize_target("WWW.Example.COM"),
        "https://WWW.Example.COM"
    );
    // TLD needs at least two characters.
    assert_eq!(normalize_target("example.c"), "example.c");
    assert_eq!(
        normalize_target("example.io/x?y=1"),
        "https://example.io/x?y=1"
    );
}

#[test]
fn normalize_target_leaves_paths_and_schemes_alone() {
    assert_eq!(normalize_target("https://x.example"), "https://x.example");
    assert_eq!(normalize_target("file:///tmp/a.html"), "file:///tmp/a.html");
    assert_eq!(normalize_target("/abs/path.html"), "/abs/path.html");
    assert_eq!(normalize_target("./rel.html"), "./rel.html");
    assert_eq!(normalize_target("../up.html"), "../up.html");
    assert_eq!(normalize_target("~/notes.md"), "~/notes.md");
    // Whitespace and backtick fences are stripped around the decision.
    assert_eq!(normalize_target("  `www.cnn.com`  "), "https://www.cnn.com");
    // Empty stays empty (the caller's required-url error).
    assert_eq!(normalize_target("   "), "");
    assert_eq!(normalize_target("`"), "");
}

#[test]
fn existing_directory_is_an_error_not_success() {
    // Upstream #95853: a directory must not report success while opening nothing.
    with_emitter_reset(|| {
        let dir = tempfile::tempdir().expect("tempdir");
        let folder = dir.path().join("Active");
        std::fs::create_dir(&folder).expect("mkdir");
        let emitted: std::sync::Arc<std::sync::Mutex<Vec<(String, Value)>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = emitted.clone();
        desktop_ui::set_emitter(Some(Box::new(move |_, event, payload| {
            sink.lock().unwrap().push((event, payload));
        })));
        let target = folder.to_string_lossy().into_owned();
        let result = open_preview_tool(&target, "");
        let parsed: Value = serde_json::from_str(&result).unwrap();
        assert!(parsed.get("error").is_some(), "{result}");
        assert!(
            parsed["error"].as_str().unwrap().to_lowercase().contains("director"),
            "{result}"
        );
        assert_ne!(parsed.get("success"), Some(&Value::Bool(true)));
        assert!(emitted.lock().unwrap().is_empty());
    });
}

#[test]
fn existing_file_still_opens() {
    with_emitter_reset(|| {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("notes.md");
        std::fs::write(&path, "hi").expect("write");
        let emitted: std::sync::Arc<std::sync::Mutex<Vec<(String, Value)>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = emitted.clone();
        desktop_ui::set_emitter(Some(Box::new(move |_, event, payload| {
            sink.lock().unwrap().push((event, payload));
        })));
        let target = path.to_string_lossy().into_owned();
        let result = open_preview_tool(&target, "");
        let parsed: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["success"], true);
        assert_eq!(parsed["url"], target.as_str());
        let got = emitted.lock().unwrap().clone();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, "preview.open");
        assert_eq!(got[0].1["url"], target.as_str());
        assert_eq!(got[0].1["label"], "");
    });
}

#[test]
fn https_url_is_not_treated_as_a_directory() {
    with_emitter_reset(|| {
        let emitted: std::sync::Arc<std::sync::Mutex<Vec<(String, Value)>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = emitted.clone();
        desktop_ui::set_emitter(Some(Box::new(move |_, event, payload| {
            sink.lock().unwrap().push((event, payload));
        })));
        let result = open_preview_tool("https://example.com/docs", "");
        let parsed: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["success"], true);
        assert_eq!(emitted.lock().unwrap()[0].0, "preview.open");
    });
}

#[test]
fn file_uri_directory_is_an_error() {
    with_emitter_reset(|| {
        let dir = tempfile::tempdir().expect("tempdir");
        let folder = dir.path().join("docs");
        std::fs::create_dir(&folder).expect("mkdir");
        let emitted: std::sync::Arc<std::sync::Mutex<Vec<(String, Value)>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = emitted.clone();
        desktop_ui::set_emitter(Some(Box::new(move |_, event, payload| {
            sink.lock().unwrap().push((event, payload));
        })));
        let uri = format!("file://{}", folder.to_string_lossy());
        let result = open_preview_tool(&uri, "");
        let parsed: Value = serde_json::from_str(&result).unwrap();
        assert!(parsed.get("error").is_some(), "{result}");
        assert!(
            parsed["error"].as_str().unwrap().to_lowercase().contains("director"),
            "{result}"
        );
        assert!(emitted.lock().unwrap().is_empty());
    });
}

#[test]
fn missing_path_still_emits() {
    // Reject only existing directories — a missing path is the renderer's call.
    with_emitter_reset(|| {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("no-such-folder");
        let target = missing.to_string_lossy().into_owned();
        let emitted: std::sync::Arc<std::sync::Mutex<Vec<(String, Value)>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = emitted.clone();
        desktop_ui::set_emitter(Some(Box::new(move |_, event, payload| {
            sink.lock().unwrap().push((event, payload));
        })));
        let result = open_preview_tool(&target, "");
        let parsed: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["success"], true);
        let got = emitted.lock().unwrap().clone();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].1["url"], target.as_str());
    });
}

#[test]
fn local_fs_path_returns_none_for_remote_urls() {
    assert!(local_fs_path("https://example.com/docs").is_none());
    assert!(local_fs_path("http://localhost:3000/app").is_none());
    assert!(local_fs_path("").is_none());
    assert!(local_fs_path("   ").is_none());
}

#[test]
fn local_fs_path_decodes_file_urls() {
    let decoded = local_fs_path("file:///tmp/a%20b.html").expect("file url");
    assert_eq!(decoded.to_string_lossy(), "/tmp/a b.html");
}

#[test]
fn is_existing_directory_matches_posix_stat() {
    let dir = tempfile::tempdir().expect("tempdir");
    let folder = dir.path().join("sub");
    std::fs::create_dir(&folder).expect("mkdir");
    let target = folder.to_string_lossy().into_owned();
    assert!(is_existing_directory(&target));
    assert!(!is_existing_directory("https://example.com/docs"));
    let missing = dir.path().join("no-such-entry");
    assert!(!is_existing_directory(&missing.to_string_lossy()));
}
