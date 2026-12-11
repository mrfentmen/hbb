//! Parity oracles for `tools/browser_use_shot.py` @ a6d60ed (167 LOC).
//! Upstream coverage: `tests/tools/test_browser_use_shot.py` (real harness CLI,
//! fake daemon transport) plus unit rows for the pure helpers.
//!
//! The oracle's fake transport answers png captures on a hidden tab with the
//! harness IPC timeout and serves real jpeg bytes that PIL re-encodes to png.
//! This crate ships no image backend (no new deps), so the fakes below serve
//! png bytes on both formats — the no-op branch of `write_shot`, byte-exact —
//! and the re-encode branch is pinned as the typed `ImageBackend` error.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use hermes_tools::browser_use_shot::{
    ACTIVATE_ALWAYS, ACTIVATE_IF_CLOUD, ACTIVATE_NEVER, HARNESS_MODULE, HELPER_CDP_TIMEOUT_S,
    JPEG_DEADLINE_S, PNG_DEADLINE_S, CaptureOptions, CdpError, ShotError, ShotFormat,
    activation_enabled, apply_max_dim, bring_to_front_if_hidden, capture_screenshot,
    default_shot_path, harness_command, harness_daemon_is_cloud, image_dimensions,
    is_harness_helper, launcher_source, needs_png_reencode, new_tab_in_front,
    should_install_capture, should_install_new_tab, visibility_state_is_hidden, write_shot,
};

/// 1x1 transparent png (67 bytes): the oracle's 8x6 red square, minimized.
const PNG_1X1: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6,
    0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 10, 73, 68, 65, 84, 120, 156, 99, 0, 1, 0, 0, 5, 0, 1,
    13, 10, 45, 180, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

/// Minimal jpeg: JFIF APP0 then SOF0 declaring 32x16.
const JPEG_32X16: &[u8] = &[
    0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x00, 0x00,
    0x01, 0x00, 0x01, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x10, 0x00, 0x20, 0x01,
    0x01, 0x11, 0x00, 0xFF, 0xD9,
];

/// Test-only base64 encoder (standard alphabet) for building CDP fixtures.
fn b64encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let mut word = 0u32;
        for (index, byte) in chunk.iter().enumerate() {
            word |= (*byte as u32) << (8 * (2 - index));
        }
        let pad = 3 - chunk.len();
        for quad in 0..4 - pad {
            out.push(ALPHABET[((word >> (18 - 6 * quad)) & 63) as usize] as char);
        }
        for _ in 0..pad {
            out.push('=');
        }
    }
    out
}

struct RecordedCall {
    method: String,
    timeout: f64,
    params: Value,
}

/// Mirrors the oracle's `_FAKE_TRANSPORT`: hidden tabs never answer png.
struct FakeHarness {
    calls: RefCell<Vec<RecordedCall>>,
    hidden: Cell<bool>,
    activate_works: bool,
    /// Base64 payload served for png captures.
    png_data: String,
    /// Base64 payload served for jpeg captures.
    jpeg_data: String,
    /// When set, every `Page.captureScreenshot` fails this way.
    capture_failure: Option<CdpError>,
    /// When set, `Runtime.evaluate` fails this way.
    evaluate_failure: Option<CdpError>,
    /// When set, `current_tab` fails.
    tab_failure: bool,
}

impl FakeHarness {
    fn new() -> Self {
        let png = b64encode(PNG_1X1);
        Self {
            calls: RefCell::new(Vec::new()),
            hidden: Cell::new(true),
            activate_works: true,
            jpeg_data: png.clone(),
            png_data: png,
            capture_failure: None,
            evaluate_failure: None,
            tab_failure: false,
        }
    }

    fn cdp(&self, method: &str, timeout: f64, params: &Value) -> Result<Value, CdpError> {
        self.calls.borrow_mut().push(RecordedCall {
            method: method.to_string(),
            timeout,
            params: params.clone(),
        });
        match method {
            "Runtime.evaluate" => match self.evaluate_failure.clone() {
                Some(err) => Err(err),
                None => {
                    let visibility = if self.hidden.get() { "hidden" } else { "visible" };
                    Ok(json!({"result": {"value": visibility}}))
                }
            },
            "Target.activateTarget" => {
                if !self.activate_works {
                    return Err(CdpError::Failed("Target.activateTarget wasn't found".to_string()));
                }
                self.hidden.set(false);
                Ok(json!({}))
            }
            "Page.captureScreenshot" => {
                if let Some(err) = self.capture_failure.clone() {
                    return Err(err);
                }
                let format = params.get("format").and_then(Value::as_str).unwrap_or("");
                if format == "png" && self.hidden.get() {
                    // The harness's own IPC timeout; the message shape is the
                    // harness's, only the deadline value matters here.
                    return Err(CdpError::Timeout(
                        "Page.captureScreenshot timed out after 10s".to_string(),
                    ));
                }
                let data = if format == "png" { &self.png_data } else { &self.jpeg_data };
                Ok(json!({"data": data}))
            }
            _ => panic!("unexpected CDP method {method}"),
        }
    }

    fn current_tab(&self) -> Result<String, CdpError> {
        if self.tab_failure {
            return Err(CdpError::Failed("no tab attached".to_string()));
        }
        Ok("T1".to_string())
    }

    fn methods(&self) -> Vec<String> {
        self.calls.borrow().iter().map(|call| call.method.clone()).collect()
    }

    fn shots(&self) -> Vec<(String, f64)> {
        self.calls
            .borrow()
            .iter()
            .filter(|call| call.method == "Page.captureScreenshot")
            .map(|call| {
                (
                    call.params.get("format").and_then(Value::as_str).unwrap_or("").to_string(),
                    call.timeout,
                )
            })
            .collect()
    }
}

fn temp_shot(name: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(name);
    (dir, path)
}

// Oracle: test_hidden_tab_screenshot_on_the_users_chrome_never_switches_their_tab.
#[test]
fn users_chrome_hidden_tab_never_switches_and_falls_back_to_jpeg() {
    let harness = FakeHarness::new();
    let (_dir, shot) = temp_shot("shot.png");
    let mut cdp =
        |method: &str, timeout: f64, params: &Value| harness.cdp(method, timeout, params);
    let mut tab = || harness.current_tab();

    let out = capture_screenshot(
        &mut cdp,
        &mut tab,
        &|| false,
        Some(&shot),
        &CaptureOptions::default(),
    )
    .expect("capture succeeds via jpeg fallback");
    assert_eq!(out, shot);
    assert_eq!(std::fs::read(&shot).expect("shot written"), PNG_1X1);

    // The user's visible tab stays put: one bounded png, then jpeg, no activation.
    assert!(!harness.methods().contains(&"Target.activateTarget".to_string()));
    let shots = harness.shots();
    assert_eq!(shots.len(), 2);
    assert_eq!(shots[0].0, "png");
    assert!(shots[0].1 <= 10.0);
    assert_eq!(shots[0].1.to_bits(), PNG_DEADLINE_S.to_bits());
    assert_eq!(shots[1].0, "jpeg");
    assert_eq!(shots[1].1.to_bits(), JPEG_DEADLINE_S.to_bits());

    let calls = harness.calls.borrow();
    let png_call = calls
        .iter()
        .find(|call| call.params.get("format").and_then(Value::as_str) == Some("png"))
        .expect("png attempt");
    assert_eq!(png_call.params.get("captureBeyondViewport"), Some(&json!(false)));
    let jpeg_call = calls
        .iter()
        .find(|call| call.params.get("format").and_then(Value::as_str) == Some("jpeg"))
        .expect("jpeg attempt");
    assert_eq!(jpeg_call.params.get("quality"), Some(&json!(90)));
    assert_eq!(jpeg_call.params.get("captureBeyondViewport"), Some(&json!(false)));
}

#[test]
fn capture_full_sets_beyond_viewport_and_default_path_is_temp_shot_png() {
    assert_eq!(default_shot_path().file_name().unwrap(), "shot.png");
    assert_eq!(default_shot_path().parent(), Some(std::env::temp_dir().as_path()));

    let harness = FakeHarness::new();
    harness.hidden.set(false);
    let (_dir, shot) = temp_shot("full.png");
    let mut cdp =
        |method: &str, timeout: f64, params: &Value| harness.cdp(method, timeout, params);
    let mut tab = || harness.current_tab();
    let options = CaptureOptions { full: true, max_dim: None };

    capture_screenshot(&mut cdp, &mut tab, &|| false, Some(&shot), &options)
        .expect("visible tab answers png first try");
    assert_eq!(harness.shots().len(), 1);
    let calls = harness.calls.borrow();
    let shot_call = calls
        .iter()
        .find(|call| call.method == "Page.captureScreenshot")
        .expect("capture attempt");
    assert_eq!(
        shot_call.params.get("captureBeyondViewport"),
        Some(&json!(true))
    );
}

// Oracle: test_hidden_tab_screenshot_on_a_cloud_browser_is_brought_to_front,
// activated case: the tab is brought to the front, so png answers first try.
#[test]
fn cloud_hidden_tab_brought_to_front_answers_png_first_try() {
    let harness = FakeHarness::new();
    let (_dir, shot) = temp_shot("shot.png");
    let mut cdp =
        |method: &str, timeout: f64, params: &Value| harness.cdp(method, timeout, params);
    let mut tab = || harness.current_tab();

    capture_screenshot(&mut cdp, &mut tab, &|| true, Some(&shot), &CaptureOptions::default())
        .expect("activated tab answers png");
    assert_eq!(std::fs::read(&shot).expect("shot written"), PNG_1X1);

    let order = harness.methods();
    assert_eq!(harness.shots().len(), 1);
    assert_eq!(harness.shots()[0].0, "png");
    assert_eq!(harness.shots()[0].1.to_bits(), PNG_DEADLINE_S.to_bits());
    assert!(order.iter().position(|method| method == "Target.activateTarget").unwrap()
        < order.iter().position(|method| method == "Page.captureScreenshot").unwrap());
}

// Oracle: same test, activation-unsupported case: one bounded png, then jpeg.
#[test]
fn cloud_hidden_tab_with_unsupported_activation_falls_back_to_jpeg() {
    let mut harness = FakeHarness::new();
    harness.activate_works = false;
    let (_dir, shot) = temp_shot("shot.png");
    let mut cdp =
        |method: &str, timeout: f64, params: &Value| harness.cdp(method, timeout, params);
    let mut tab = || harness.current_tab();

    capture_screenshot(&mut cdp, &mut tab, &|| true, Some(&shot), &CaptureOptions::default())
        .expect("unsupported activation still captures via jpeg");
    assert_eq!(std::fs::read(&shot).expect("shot written"), PNG_1X1);

    let shots: Vec<String> = harness.shots().into_iter().map(|(format, _)| format).collect();
    assert_eq!(shots, ["png", "jpeg"]);
    assert!(harness.methods().contains(&"Target.activateTarget".to_string()));
}

// Oracle: test_new_tab_is_brought_to_front_only_on_a_cloud_browser.
#[test]
fn new_tab_activates_only_on_a_cloud_browser() {
    for (activate, expect_activation) in [(true, true), (false, false)] {
        let harness = FakeHarness::new();
        let mut cdp =
        |method: &str, timeout: f64, params: &Value| harness.cdp(method, timeout, params);
        let mut open = |url: &str| {
            assert_eq!(url, "about:blank");
            Some("T2".to_string())
        };
        let tid = new_tab_in_front(&mut open, &mut cdp, &|| activate, "about:blank");
        assert_eq!(tid, Some("T2".to_string()));
        let activations: Vec<&RecordedCall> = harness
            .calls
            .borrow()
            .iter()
            .filter(|call| call.method == "Target.activateTarget")
            .collect();
        if expect_activation {
            assert_eq!(activations.len(), 1);
            assert_eq!(activations[0].params.get("targetId"), Some(&json!("T2")));
            assert_eq!(activations[0].timeout.to_bits(), HELPER_CDP_TIMEOUT_S.to_bits());
        } else {
            assert!(activations.is_empty());
        }
    }
}

// Oracle: test_cloud_new_tab_survives_a_provider_rejecting_activation.
#[test]
fn cloud_new_tab_survives_rejected_activation() {
    let mut harness = FakeHarness::new();
    harness.activate_works = false;
    let mut cdp =
        |method: &str, timeout: f64, params: &Value| harness.cdp(method, timeout, params);
    let mut open = |_: &str| Some("T2".to_string());
    let tid = new_tab_in_front(&mut open, &mut cdp, &|| true, "about:blank");
    assert_eq!(tid, Some("T2".to_string()));
    let targets: Vec<&Value> = harness
        .calls
        .borrow()
        .iter()
        .filter(|call| call.method == "Target.activateTarget")
        .map(|call| &call.params["targetId"])
        .collect();
    assert_eq!(targets, [&json!("T2")]);
}

#[test]
fn new_tab_returns_none_without_opening_and_skips_empty_ids() {
    let harness = FakeHarness::new();
    let mut cdp =
        |method: &str, timeout: f64, params: &Value| harness.cdp(method, timeout, params);
    let mut open_none = |_: &str| None;
    assert_eq!(new_tab_in_front(&mut open_none, &mut cdp, &|| true, "about:blank"), None);
    assert!(harness.calls.borrow().is_empty());

    let mut open_empty = |_: &str| Some(String::new());
    assert_eq!(
        new_tab_in_front(&mut open_empty, &mut cdp, &|| true, "about:blank"),
        Some(String::new())
    );
    assert!(harness.calls.borrow().is_empty());
}

// Oracle: test_autospawn_route_activates_only_when_the_harness_actually_reached_cloud.
#[test]
fn autospawn_route_activates_only_when_daemon_reached_cloud() {
    for (daemon_kind, expect) in [
        (Some("cloud"), vec!["T1", "T2"]),
        (Some("local"), vec![]),
        (None, vec![]),
    ] {
        let harness = FakeHarness::new();
        let check = || harness_daemon_is_cloud(daemon_kind);
        let mut cdp =
        |method: &str, timeout: f64, params: &Value| harness.cdp(method, timeout, params);
        let mut tab = || harness.current_tab();
        let (_dir, shot) = temp_shot("shot.png");
        capture_screenshot(&mut cdp, &mut tab, &check, Some(&shot), &CaptureOptions::default())
            .expect("capture succeeds either way");
        let mut open = |_: &str| Some("T2".to_string());
        let tid = new_tab_in_front(&mut open, &mut cdp, &check, "about:blank");
        assert_eq!(tid, Some("T2".to_string()));

        let activations: Vec<String> = harness
            .calls
            .borrow()
            .iter()
            .filter(|call| call.method == "Target.activateTarget")
            .map(|call| {
                call.params.get("targetId").and_then(Value::as_str).unwrap_or("").to_string()
            })
            .collect();
        let expect: Vec<String> = expect.into_iter().map(str::to_string).collect();
        assert_eq!(activations, expect, "daemon kind {daemon_kind:?}");
    }
}

// Both bounded attempts time out: the exact upstream RuntimeError text.
#[test]
fn double_timeout_reports_both_deadlines() {
    let mut failing = FakeHarness::new();
    failing.capture_failure = Some(CdpError::Timeout("hung".to_string()));
    let (_dir, shot) = temp_shot("shot.png");
    let mut cdp =
        |method: &str, timeout: f64, params: &Value| failing.cdp(method, timeout, params);
    let mut tab = || failing.current_tab();
    let err = capture_screenshot(
        &mut cdp,
        &mut tab,
        &|| false,
        Some(&shot),
        &CaptureOptions::default(),
    )
    .expect_err("both attempts time out");
    assert!(matches!(err, ShotError::Timeout(_)));
    assert_eq!(
        err.to_string(),
        "Page.captureScreenshot timed out (png after 10s, jpeg after 60s)"
    );
    assert!(!shot.exists());
}

#[test]
fn non_timeout_png_failure_propagates_without_fallback() {
    let mut harness = FakeHarness::new();
    harness.capture_failure = Some(CdpError::Failed("boom".to_string()));
    let (_dir, shot) = temp_shot("shot.png");
    let mut cdp =
        |method: &str, timeout: f64, params: &Value| harness.cdp(method, timeout, params);
    let mut tab = || harness.current_tab();
    let err = capture_screenshot(
        &mut cdp,
        &mut tab,
        &|| false,
        Some(&shot),
        &CaptureOptions::default(),
    )
    .expect_err("non-timeout failure propagates");
    assert!(matches!(err, ShotError::Cdp(_)));
    assert_eq!(harness.shots().len(), 1);
}

#[test]
fn invalid_base64_and_missing_data_are_typed_errors() {
    let (_dir, shot) = temp_shot("shot.png");

    // Truncated quantum: invalid base64, never written.
    let mut bad_b64 = FakeHarness::new();
    bad_b64.hidden.set(false);
    bad_b64.png_data = "a".to_string();
    let mut cdp = |method: &str, timeout: f64, params: &Value| bad_b64.cdp(method, timeout, params);
    let mut tab = || bad_b64.current_tab();
    let err = capture_screenshot(
        &mut cdp,
        &mut tab,
        &|| false,
        Some(&shot),
        &CaptureOptions::default(),
    )
    .expect_err("bad base64 fails");
    assert!(matches!(err, ShotError::Base64(_)));

    // No "data" field: the upstream KeyError arm.
    let no_data = FakeHarness::new();
    no_data.hidden.set(false);
    let mut cdp = |method: &str, timeout: f64, params: &Value| {
        no_data.calls.borrow_mut().push(RecordedCall {
            method: method.to_string(),
            timeout,
            params: params.clone(),
        });
        Ok(json!({}))
    };
    let mut tab = || no_data.current_tab();
    let err = capture_screenshot(
        &mut cdp,
        &mut tab,
        &|| false,
        Some(&shot),
        &CaptureOptions::default(),
    )
    .expect_err("missing data fails");
    assert!(matches!(err, ShotError::MissingData));

    // Well-formed "hello" payload passes through byte-exact.
    let mut hello = FakeHarness::new();
    hello.hidden.set(false);
    hello.png_data = "aGVsbG8=".to_string();
    let (_dir2, bin) = temp_shot("hello.bin");
    let mut cdp = |method: &str, timeout: f64, params: &Value| hello.cdp(method, timeout, params);
    let mut tab = || hello.current_tab();
    capture_screenshot(&mut cdp, &mut tab, &|| false, Some(&bin), &CaptureOptions::default())
        .expect("hello decodes");
    assert_eq!(std::fs::read(&bin).expect("payload written"), b"hello");
}

#[test]
fn bring_to_front_only_activates_hidden_tabs_and_swallows_errors() {
    // Visible tab: evaluate only, no activation.
    let harness = FakeHarness::new();
    harness.hidden.set(false);
    let mut cdp =
        |method: &str, timeout: f64, params: &Value| harness.cdp(method, timeout, params);
    let mut tab = || harness.current_tab();
    bring_to_front_if_hidden(&mut cdp, &mut tab);
    assert_eq!(harness.methods(), ["Runtime.evaluate"]);

    // Hidden tab: activation carries the attached tab id.
    let harness = FakeHarness::new();
    let mut cdp =
        |method: &str, timeout: f64, params: &Value| harness.cdp(method, timeout, params);
    let mut tab = || harness.current_tab();
    bring_to_front_if_hidden(&mut cdp, &mut tab);
    assert!(!harness.hidden.get());
    let calls = harness.calls.borrow();
    assert_eq!(calls[1].method, "Target.activateTarget");
    assert_eq!(calls[1].params.get("targetId"), Some(&json!("T1")));

    // A CDP error or a missing tab never escapes: capture is attempted anyway.
    let mut failing = FakeHarness::new();
    failing.evaluate_failure = Some(CdpError::Failed("ipc down".to_string()));
    let mut cdp = |method: &str, timeout: f64, params: &Value| failing.cdp(method, timeout, params);
    let mut tab = || failing.current_tab();
    bring_to_front_if_hidden(&mut cdp, &mut tab);
    assert_eq!(failing.calls.borrow().len(), 1);

    let mut no_tab = FakeHarness::new();
    no_tab.tab_failure = true;
    let mut cdp = |method: &str, timeout: f64, params: &Value| no_tab.cdp(method, timeout, params);
    let mut tab = || no_tab.current_tab();
    bring_to_front_if_hidden(&mut cdp, &mut tab);
    assert_eq!(no_tab.methods(), ["Runtime.evaluate"]);

    // Only exactly "hidden" triggers activation.
    assert!(visibility_state_is_hidden(&json!({"result": {"value": "hidden"}})));
    for state in [
        json!({"result": {"value": "visible"}}),
        json!({"result": {}}),
        json!({}),
        json!({"result": {"value": 1}}),
    ] {
        assert!(!visibility_state_is_hidden(&state));
    }
}

#[test]
fn write_shot_trusts_the_extension_without_a_pixel_backend() {
    let dir = tempfile::tempdir().expect("tempdir");
    let png_path = dir.path().join("shot.png");
    let upper_path = dir.path().join("SHOT.PNG");
    let jpg_path = dir.path().join("shot.jpg");

    // Png bytes land byte-exact whatever the format label says.
    write_shot(PNG_1X1, &png_path, ShotFormat::Png).expect("png write");
    assert_eq!(std::fs::read(&png_path).expect("read back"), PNG_1X1);
    write_shot(PNG_1X1, &upper_path, ShotFormat::Jpeg).expect("already-png jpeg write");
    assert_eq!(std::fs::read(&upper_path).expect("read back"), PNG_1X1);

    // A real jpeg payload for a .png path needs the PIL re-encode: typed
    // error, never a mislabeled file.
    let jpegish = b"\xff\xd8fake-jpeg-bytes";
    assert!(matches!(
        write_shot(jpegish, &png_path, ShotFormat::Jpeg),
        Err(ShotError::ImageBackend(_))
    ));
    // A non-png path takes any bytes as-is.
    write_shot(jpegish, &jpg_path, ShotFormat::Jpeg).expect("jpg write");
    assert_eq!(std::fs::read(&jpg_path).expect("read back"), jpegish);

    // The extension predicate is case-insensitive and format-gated.
    assert!(needs_png_reencode(ShotFormat::Jpeg, Path::new("a.png")));
    assert!(needs_png_reencode(ShotFormat::Jpeg, Path::new("a.PNG")));
    assert!(!needs_png_reencode(ShotFormat::Png, Path::new("a.png")));
    assert!(!needs_png_reencode(ShotFormat::Jpeg, Path::new("a.jpg")));
    assert!(!needs_png_reencode(ShotFormat::Jpeg, Path::new("noext")));
}

#[test]
fn max_dim_keeps_fitting_shots_and_refuses_real_resizes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let fitting = dir.path().join("fit.png");
    std::fs::write(&fitting, PNG_1X1).expect("fixture");
    apply_max_dim(&fitting, 1800).expect("1x1 fits");
    assert_eq!(std::fs::read(&fitting).expect("untouched"), PNG_1X1);

    // Same bytes with a 3000x2000 IHDR: sniffed, then refused without a backend.
    let mut big = PNG_1X1.to_vec();
    big[16..20].copy_from_slice(&3000u32.to_be_bytes());
    big[20..24].copy_from_slice(&2000u32.to_be_bytes());
    let oversized = dir.path().join("big.png");
    std::fs::write(&oversized, &big).expect("fixture");
    assert_eq!(image_dimensions(&big), Some((3000, 2000)));
    assert!(matches!(
        apply_max_dim(&oversized, 1800),
        Err(ShotError::ImageBackend(_))
    ));

    let garbage = dir.path().join("garbage.png");
    std::fs::write(&garbage, b"not an image").expect("fixture");
    assert!(matches!(
        apply_max_dim(&garbage, 1800),
        Err(ShotError::ImageBackend(_))
    ));

    // Dimension sniffing covers png IHDR and jpeg SOF0/1/2.
    assert_eq!(image_dimensions(PNG_1X1), Some((1, 1)));
    assert_eq!(image_dimensions(JPEG_32X16), Some((32, 16)));
    assert_eq!(image_dimensions(b"not an image"), None);
    assert_eq!(image_dimensions(&PNG_1X1[..10]), None);
}

#[test]
fn install_predicates_mirror_the_harness_module_check() {
    assert_eq!(HARNESS_MODULE, "browser_harness.helpers");
    assert!(is_harness_helper("browser_harness.helpers"));
    assert!(!is_harness_helper("agent_helpers"));
    assert!(!is_harness_helper(""));

    assert!(should_install_capture("browser_harness.helpers"));
    assert!(!should_install_capture("agent_helpers"));
    // Capture installs even when activation is off; new tabs stay put.
    assert!(should_install_new_tab("browser_harness.helpers", ACTIVATE_ALWAYS));
    assert!(should_install_new_tab("browser_harness.helpers", ACTIVATE_IF_CLOUD));
    assert!(!should_install_new_tab("browser_harness.helpers", ACTIVATE_NEVER));
    assert!(!should_install_new_tab("agent_helpers", ACTIVATE_ALWAYS));
}

#[test]
fn activation_modes_and_daemon_kind_match_upstream() {
    assert_eq!(
        (ACTIVATE_NEVER, ACTIVATE_ALWAYS, ACTIVATE_IF_CLOUD),
        ("never", "always", "if-cloud")
    );
    assert!(harness_daemon_is_cloud(Some("cloud")));
    assert!(!harness_daemon_is_cloud(Some("local")));
    assert!(!harness_daemon_is_cloud(None));

    let cloud = || true;
    let local = || false;
    assert!(activation_enabled(ACTIVATE_ALWAYS, &local));
    assert!(!activation_enabled(ACTIVATE_NEVER, &cloud));
    assert!(activation_enabled(ACTIVATE_IF_CLOUD, &cloud));
    assert!(!activation_enabled(ACTIVATE_IF_CLOUD, &local));
    assert!(!activation_enabled("bogus", &cloud));
}

#[test]
fn harness_command_only_rewrites_the_harness_module_run() {
    let launcher = launcher_source("/abs/tools/browser_use_shot.py", "always");
    assert!(launcher.contains("hermes_browser_use_shot"));
    assert!(launcher.contains(r#""/abs/tools/browser_use_shot.py""#));
    assert!(launcher.contains(r#"activate="always""#));
    assert!(launcher.contains("runpy.run_module('browser_harness.run'"));

    let cmd = vec!["py".to_string(), "-m".to_string(), "browser_harness.run".to_string()];
    assert_eq!(
        harness_command(&cmd, "always", "/abs/tools/browser_use_shot.py"),
        vec!["py".to_string(), "-c".to_string(), launcher]
    );
    for other in [
        vec!["py".to_string(), "run.py".to_string()],
        vec!["py".to_string()],
        vec![
            "py".to_string(),
            "-m".to_string(),
            "browser_harness.run".to_string(),
            "extra".to_string(),
        ],
        vec!["py".to_string(), "-m".to_string(), "other".to_string()],
    ] {
        assert_eq!(harness_command(&other, "always", "/abs/x.py"), other);
    }
}

#[test]
fn constants_match_the_oracle_deadlines() {
    assert_eq!(PNG_DEADLINE_S.to_bits(), 10.0f64.to_bits());
    assert_eq!(JPEG_DEADLINE_S.to_bits(), 60.0f64.to_bits());
    assert_eq!(HELPER_CDP_TIMEOUT_S.to_bits(), 5.0f64.to_bits());
    assert_eq!(ShotFormat::Png.as_str(), "png");
    assert_eq!(ShotFormat::Jpeg.as_str(), "jpeg");
    assert_eq!(ShotFormat::Png.to_string(), "png");
}
