//! Parity oracles for `bots/desktop/thumbnail.py` @ a6d60ed (via the
//! `tools/bot_desktop/thumbnail.py` shim).
//!
//! Upstream tests: `tests/bots/desktop/test_bot_desktop_thumbnail.py`
//! (concurrent XAUTHORITY swap) and
//! `tests/bots/desktop/test_bot_desktop_runtime.py:57-61` (no screen ->
//! `None` without grabbing).

use hermes_tools::bot_desktop_thumbnail::{
    effective_xauthority, encode_base64, fit_within, is_jpeg, jpeg_to_data_url, plan_thumbnail,
    resolve_thumbnail, sandbox_child_env, with_swapped_xauthority, ThumbnailRoute, DATA_URL_PREFIX,
    DEFAULT_QUALITY, THUMB_MAX_H, THUMB_MAX_W,
};
use std::collections::HashMap;
use std::sync::{Arc, Barrier};

// Minimal bytes starting with the JPEG SOI marker.
const TINY_JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xD9];

#[test]
fn defaults_match_upstream_constants() {
    assert_eq!((THUMB_MAX_W, THUMB_MAX_H), (960, 600));
    assert_eq!(DEFAULT_QUALITY, 72);
}

#[test]
fn no_running_screen_returns_none_without_grabbing() {
    // test_bot_desktop_runtime.py:57-61: DISPLAY published but no launcher.
    assert_eq!(
        plan_thumbnail(Some(":99"), false, false),
        ThumbnailRoute::NoLauncher
    );
    assert_eq!(
        resolve_thumbnail(Some(":99"), false, None, false, Some(TINY_JPEG)),
        None
    );
    // No DISPLAY at all.
    assert_eq!(plan_thumbnail(None, false, true), ThumbnailRoute::NoScreen);
    assert_eq!(plan_thumbnail(Some(""), false, true), ThumbnailRoute::NoScreen);
    assert_eq!(
        resolve_thumbnail(None, false, None, true, Some(TINY_JPEG)),
        None
    );
}

#[test]
fn sandbox_bytes_win_over_host_bytes() {
    let sandbox = &[0xFF, 0xD8, 0x01, 0x02];
    let host = &[0xFF, 0xD8, 0x03, 0x04];
    let out = resolve_thumbnail(Some(":91"), true, Some(sandbox), false, Some(host))
        .expect("sandbox screen up with bytes");
    assert!(out.starts_with(DATA_URL_PREFIX));
    assert!(out.ends_with(&encode_base64(sandbox)));
    assert!(!out.ends_with(&encode_base64(host)));
}

#[test]
fn missing_or_bad_sandbox_jpeg_is_none() {
    assert_eq!(resolve_thumbnail(Some(":91"), true, None, false, None), None);
    assert_eq!(resolve_thumbnail(Some(":91"), true, Some(&[]), false, None), None);
    assert_eq!(
        resolve_thumbnail(Some(":91"), true, Some(b"not-a-jpeg"), false, None),
        None
    );
}

#[test]
fn jpeg_gate_and_data_url_wrap() {
    assert!(is_jpeg(TINY_JPEG));
    assert!(!is_jpeg(&[]));
    assert!(!is_jpeg(b"\x89PNG\r\n"));
    // Known vector: FF D8 FF D9 -> "/9j/2Q==".
    assert_eq!(encode_base64(TINY_JPEG), "/9j/2Q==");
    assert_eq!(
        jpeg_to_data_url(TINY_JPEG).unwrap(),
        format!("{DATA_URL_PREFIX}/9j/2Q==")
    );
    assert_eq!(jpeg_to_data_url(&[]), None);
    assert_eq!(jpeg_to_data_url(b"plain"), None);
}

#[test]
fn fit_shrinks_to_box_and_never_upscales() {
    // 1920x1200 into 960x600 keeps aspect.
    assert_eq!(fit_within((1920, 1200), (960, 600)), (960, 600));
    // Wide image binds on width.
    assert_eq!(fit_within((1920, 400), (960, 600)), (960, 200));
    // Tall image binds on height.
    assert_eq!(fit_within((400, 1200), (960, 600)), (200, 600));
    // Already small: Pillow thumbnail() never enlarges.
    assert_eq!(fit_within((100, 100), (960, 600)), (100, 100));
    assert_eq!(fit_within((0, 10), (960, 600)), (0, 0));
}

#[test]
fn xauthority_swap_sets_and_restores() {
    std::env::remove_var("XAUTHORITY");
    let seen = with_swapped_xauthority(Some("/tmp/xauth-a"), || {
        std::env::var("XAUTHORITY").unwrap()
    });
    assert_eq!(seen, "/tmp/xauth-a");
    assert!(std::env::var_os("XAUTHORITY").is_none());

    std::env::set_var("XAUTHORITY", "/tmp/orig");
    with_swapped_xauthority(Some("/tmp/other"), || {
        assert_eq!(std::env::var("XAUTHORITY").unwrap(), "/tmp/other");
    });
    assert_eq!(std::env::var("XAUTHORITY").unwrap(), "/tmp/orig");
    // Empty published cookie: no swap, previous kept.
    with_swapped_xauthority(Some(""), || {
        assert_eq!(std::env::var("XAUTHORITY").unwrap(), "/tmp/orig");
    });
    std::env::remove_var("XAUTHORITY");
}

#[test]
fn concurrent_grabs_each_see_their_own_cookie() {
    // Mirrors test_bot_desktop_thumbnail.py: two profiles on worker threads
    // must each see their own cookie file; the process env is clean after.
    std::env::remove_var("XAUTHORITY");
    let barrier = Arc::new(Barrier::new(2));
    let seen = Arc::new(std::sync::Mutex::new(HashMap::new()));
    let mut handles = Vec::new();
    for (display, cookie) in [(":91", "/tmp/xauth-a"), (":92", "/tmp/xauth-b")] {
        let b = Arc::clone(&barrier);
        let s = Arc::clone(&seen);
        handles.push(std::thread::spawn(move || {
            b.wait();
            with_swapped_xauthority(Some(cookie), || {
                std::thread::sleep(std::time::Duration::from_millis(50));
                s.lock()
                    .unwrap()
                    .insert(display.to_string(), std::env::var("XAUTHORITY").unwrap());
            });
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let seen = seen.lock().unwrap();
    assert_eq!(seen.get(":91").map(String::as_str), Some("/tmp/xauth-a"));
    assert_eq!(seen.get(":92").map(String::as_str), Some("/tmp/xauth-b"));
    assert!(std::env::var_os("XAUTHORITY").is_none());
}

#[test]
fn sandbox_child_env_keeps_display_and_cookie_only() {
    let published: HashMap<String, String> = [
        ("DISPLAY", ":20"),
        ("XAUTHORITY", "/tmp/xauth"),
        ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/tmp/bus"),
        ("WAYLAND_DISPLAY", "wayland-0"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let child = sandbox_child_env(&published);
    assert_eq!(child.len(), 2);
    assert_eq!(child.get("DISPLAY").map(String::as_str), Some(":20"));
    assert_eq!(
        child.get("XAUTHORITY").map(String::as_str),
        Some("/tmp/xauth")
    );
}

#[test]
fn empty_published_cookie_means_no_swap() {
    assert_eq!(effective_xauthority(Some("")), None);
    assert_eq!(effective_xauthority(None), None);
    assert_eq!(
        effective_xauthority(Some("/tmp/x")),
        Some("/tmp/x".to_string())
    );
}
