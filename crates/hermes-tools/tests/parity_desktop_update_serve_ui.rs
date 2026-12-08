//! Parity oracles for `scripts/desktop-update/serve-ui.py` @ a6d60ed,
//! via `hermes_tools::desktop_update_serve_ui`.
//!
//! Upstream oracle:
//! `tests/scripts/desktop_update/test_desktop_update_shim_progress.py` —
//! `test_elapsed_advances_between_publishes`,
//! `test_every_state_carries_a_clock`,
//! `test_unreadable_status_still_serves_a_running_state` (real `serve-ui.py`
//! plus a real status file, no mocks). These tests pin the same contract
//! through the pure seam (`serve_path` / `render_progress_body` / `route`);
//! the only I/O is real temp-file reads plus a real loopback bind.

use hermes_tools::desktop_update_serve_ui::{
    bind_loopback, elapsed_seconds, load_html, owner_gone, parse_argv, render_progress_body,
    route, serve_path, watchdog_active, CACHE_CONTROL, HTML_CONTENT_TYPE, JSON_CONTENT_TYPE,
    ServeRoute, ServeUiError,
};

fn body_json(body: &[u8]) -> serde_json::Value {
    serde_json::from_slice(body).expect("progress body is JSON")
}

#[test]
fn elapsed_advances_between_publishes() {
    // Upstream: clock stamped per request, not frozen at publish.
    let status = br#"{"status":"running","message":"Updating code and dependencies"}"#;
    let first = body_json(&render_progress_body(Some(status), 1_700_000_000.0, 1_700_000_000.0));
    let second = body_json(&render_progress_body(Some(status), 1_700_000_001.2, 1_700_000_000.0));
    assert_eq!(first["status"], "running");
    assert_eq!(second["message"], first["message"]);
    assert_eq!(second["message"], "Updating code and dependencies");
    assert!(second["elapsed_seconds"].as_i64().unwrap() > first["elapsed_seconds"].as_i64().unwrap());
}

#[test]
fn every_state_carries_a_clock() {
    // Upstream matrix, including the stage-less running state.
    for (state, message) in [
        ("running", ""),
        ("running", "Installing the new app"),
        ("done", ""),
        ("manual", "Reopen Hermes to finish."),
        ("error", "Update failed."),
    ] {
        let raw = serde_json::to_vec(&serde_json::json!({"status": state, "message": message}))
            .unwrap();
        let served = body_json(&render_progress_body(Some(&raw), 100.0, 90.0));
        assert_eq!(served["status"], state);
        assert_eq!(served["message"], message);
        assert!(served["elapsed_seconds"].as_i64().unwrap() >= 0);
    }
}

#[test]
fn unreadable_status_still_serves_running() {
    // Corrupt bytes and missing file both fall back; never frozen.
    for raw in [None, Some(&b"}not json{"[..]), Some(&b""[..])] {
        let served = body_json(&render_progress_body(raw, 50.0, 40.0));
        assert_eq!(served["status"], "running");
        assert!(served["elapsed_seconds"].as_i64().unwrap() >= 0);
    }
}

#[test]
fn non_object_json_falls_back_to_running() {
    for raw in [&b"[1,2]"[..], &b"\"str\""[..], &b"42"[..], &b"null"[..]] {
        let served = body_json(&render_progress_body(Some(raw), 50.0, 40.0));
        assert_eq!(served["status"], "running");
        assert_eq!(served["message"], "");
    }
}

#[test]
fn filed_elapsed_is_overwritten_and_extras_survive() {
    let raw = br#"{"status":"done","message":"","elapsed_seconds":1,"stage":"x"}"#;
    let served = body_json(&render_progress_body(Some(raw), 200.0, 100.0));
    assert_eq!(served["elapsed_seconds"], 100);
    assert_eq!(served["stage"], "x");
}

#[test]
fn elapsed_clamps_negative_to_zero() {
    assert_eq!(elapsed_seconds(90.0, 100.0), 0);
    assert_eq!(elapsed_seconds(100.0, 100.0), 0);
    assert_eq!(elapsed_seconds(101.9, 100.0), 1);
}

#[test]
fn routing_matches_upstream_do_get() {
    assert_eq!(route("/progress"), ServeRoute::Progress);
    // Upstream uses startswith: query strings and subpaths stay on /progress.
    assert_eq!(route("/progress?x=1"), ServeRoute::Progress);
    assert_eq!(route("/progress/"), ServeRoute::Progress);
    assert_eq!(route("/"), ServeRoute::Root);
    assert_eq!(route("/other"), ServeRoute::NotFound);
    assert_eq!(route("/Progress"), ServeRoute::NotFound);
    assert_eq!(route(""), ServeRoute::NotFound);
}

#[test]
fn serve_path_shapes_responses() {
    let html = b"<html>hi</html>";
    let status = br#"{"status":"running","message":"m"}"#;
    let root = serve_path("/", html, Some(status), 10.0, 0.0);
    assert_eq!(root.status, 200);
    assert_eq!(root.content_type, Some(HTML_CONTENT_TYPE));
    assert_eq!(root.body, html);
    assert_eq!(root.content_length(), html.len());
    assert_eq!(root.cache_control(), Some(CACHE_CONTROL));

    let prog = serve_path("/progress", html, Some(status), 10.0, 0.0);
    assert_eq!(prog.status, 200);
    assert_eq!(prog.content_type, Some(JSON_CONTENT_TYPE));
    assert_eq!(prog.cache_control(), Some(CACHE_CONTROL));
    let v = body_json(&prog.body);
    assert_eq!(v["status"], "running");

    let missing = serve_path("/nope", html, Some(status), 10.0, 0.0);
    assert_eq!(missing.status, 404);
    assert_eq!(missing.content_type, None);
    assert!(missing.body.is_empty());
    assert_eq!(missing.cache_control(), None);
}

#[test]
fn argv_parsing_covers_upstream_positions() {
    let argv = vec![
        "serve-ui".to_string(),
        "ui.html".to_string(),
        "status".to_string(),
        "123.5".to_string(),
        "42".to_string(),
    ];
    let cfg = parse_argv(&argv).unwrap();
    assert_eq!(cfg.html_path.to_str().unwrap(), "ui.html");
    assert_eq!(cfg.started_at_secs, 123.5);
    assert_eq!(cfg.owner_pid, 42);

    let minimal = vec!["serve-ui".to_string(), "h".to_string(), "s".to_string()];
    let cfg = parse_argv(&minimal).unwrap();
    assert_eq!(cfg.owner_pid, 0);

    assert_eq!(
        parse_argv(&["serve-ui".to_string()]),
        Err(ServeUiError::MissingArgs)
    );
    assert_eq!(
        parse_argv(&["p".to_string(), "h".to_string(), "s".to_string(), "nope".to_string()]),
        Err(ServeUiError::InvalidStartedAt)
    );
    assert_eq!(
        parse_argv(&[
            "p".to_string(),
            "h".to_string(),
            "s".to_string(),
            "1.0".to_string(),
            "x".to_string()
        ]),
        Err(ServeUiError::InvalidOwnerPid)
    );
}

#[test]
fn html_load_reads_real_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ui.html");
    std::fs::write(&path, b"<html>x</html>").unwrap();
    assert_eq!(load_html(&path).unwrap(), b"<html>x</html>");
    assert!(load_html(&dir.path().join("missing")).is_err());
}

#[test]
fn watchdog_only_with_positive_pid() {
    assert!(!watchdog_active(0));
    assert!(!watchdog_active(-3));
    assert!(watchdog_active(1));
    assert!(!owner_gone(0));
    assert!(!owner_gone(-1));
}

#[cfg(unix)]
#[test]
fn gone_pid_reports_gone() {
    // `i32::MAX` is not a live PID on any test host.
    assert!(owner_gone(i64::from(i32::MAX)));
}

#[test]
fn bind_loopback_reports_ephemeral_port() {
    let (_listener, port) = bind_loopback().unwrap();
    assert!(port != 0);
}
