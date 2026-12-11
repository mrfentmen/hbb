//! Parity oracles for
//! `optional-skills/web-development/har-derived-api-client/scripts/har_capture_cdp.py`
//! @ a6d60ed.
//!
//! Upstream has no dedicated test for this script; the observable contract is
//! `run_action`'s `split(":", 2)` dispatch, the `--wait 3.0` default, the
//! `_har_entry` shape (UTF-8-else-base64 body, empty `queryString`, `postData`
//! only when a post body exists, status 0 with no response), the
//! `{"log": {"version": "1.2", ...}}` envelope, and the fail-fast loop (a
//! failing action raises before any HAR flush). The CDP browser backend is an
//! executor seam (no driver in the frozen `Cargo.toml`); these tests cover
//! parsing, config, entry/envelope builders, constants, and the pure run loop
//! with a recording driver defined here in `tests/`.

use hermes_tools::har_capture_cdp::{
    Action, CdpCaptureConfig, CdpPageDriver, HarCaptureCdpError, ObservedRequest,
    ObservedResponse, PostedData, build_har_entry, build_har_log, encode_body,
    parse_action_spec, run_actions, CREATOR_NAME, CREATOR_VERSION, DEFAULT_WAIT_SECS,
    HAR_VERSION, NETWORK_IDLE_TIMEOUT_MS,
};

struct RecordingDriver {
    calls: Vec<String>,
    idle_calls: usize,
    idle_fails: bool,
    fail_on_click: Option<String>,
}

impl RecordingDriver {
    fn ok() -> Self {
        Self {
            calls: Vec::new(),
            idle_calls: 0,
            idle_fails: false,
            fail_on_click: None,
        }
    }
}

impl CdpPageDriver for RecordingDriver {
    fn fill(&mut self, selector: &str, text: &str) -> Result<(), HarCaptureCdpError> {
        self.calls.push(format!("fill:{selector}:{text}"));
        Ok(())
    }

    fn press(&mut self, selector: &str, key: &str) -> Result<(), HarCaptureCdpError> {
        self.calls.push(format!("press:{selector}:{key}"));
        Ok(())
    }

    fn click(&mut self, selector: &str) -> Result<(), HarCaptureCdpError> {
        if self.fail_on_click.as_deref() == Some(selector) {
            return Err(HarCaptureCdpError::Driver("click failed".to_string()));
        }
        self.calls.push(format!("click:{selector}"));
        Ok(())
    }

    fn goto(&mut self, url: &str) -> Result<(), HarCaptureCdpError> {
        self.calls.push(format!("goto:{url}"));
        Ok(())
    }

    fn sleep_secs(&mut self, seconds: f64) -> Result<(), HarCaptureCdpError> {
        self.calls.push(format!("sleep:{seconds}"));
        Ok(())
    }

    fn wait_for_network_idle(&mut self) -> Result<(), HarCaptureCdpError> {
        self.idle_calls += 1;
        if self.idle_fails {
            return Err(HarCaptureCdpError::Driver("never idle".to_string()));
        }
        Ok(())
    }
}

fn text_request() -> ObservedRequest {
    ObservedRequest {
        resource_type: "xhr".to_string(),
        method: "POST".to_string(),
        url: "https://api.example.com/search?q=x".to_string(),
        headers: vec![("content-type".to_string(), "application/json".to_string())],
        post_data: Some(PostedData {
            mime_type: "application/json".to_string(),
            text: r#"{"q":"x"}"#.to_string(),
        }),
    }
}

#[test]
fn parse_all_five_action_kinds() {
    assert_eq!(
        parse_action_spec("fill:#q:hello").unwrap(),
        Action::Fill {
            selector: "#q".to_string(),
            text: "hello".to_string(),
        }
    );
    assert_eq!(
        parse_action_spec("press:#q:Enter").unwrap(),
        Action::Press {
            selector: "#q".to_string(),
            key: "Enter".to_string(),
        }
    );
    assert_eq!(
        parse_action_spec("click:#go").unwrap(),
        Action::Click {
            selector: "#go".to_string(),
        }
    );
    // `goto` rejoins on ":", so `http://...` survives `split(":", 2)`.
    assert_eq!(
        parse_action_spec("goto:https://example.com/a?b=c").unwrap(),
        Action::Goto {
            url: "https://example.com/a?b=c".to_string(),
        }
    );
    assert_eq!(
        parse_action_spec("sleep:1.5").unwrap(),
        Action::Sleep { seconds: 1.5 }
    );
}

#[test]
fn parse_rejects_unknown_short_and_bad_sleep() {
    assert_eq!(
        parse_action_spec("hover:#x").unwrap_err(),
        HarCaptureCdpError::UnknownAction("hover:#x".to_string())
    );
    assert_eq!(
        parse_action_spec("click").unwrap_err(),
        HarCaptureCdpError::MissingField {
            kind: "click".to_string(),
            spec: "click".to_string(),
        }
    );
    assert_eq!(
        parse_action_spec("fill:#q").unwrap_err(),
        HarCaptureCdpError::MissingField {
            kind: "fill".to_string(),
            spec: "fill:#q".to_string(),
        }
    );
    assert_eq!(
        parse_action_spec("sleep:soon").unwrap_err(),
        HarCaptureCdpError::InvalidSleep {
            spec: "sleep:soon".to_string(),
            value: "soon".to_string(),
        }
    );
}

#[test]
fn config_defaults_wait_and_keeps_optional_goto() {
    let cfg = CdpCaptureConfig::new("ws://127.0.0.1:9222", "out.har", None, None, &[]).unwrap();
    assert_eq!(cfg.wait_secs, DEFAULT_WAIT_SECS);
    assert_eq!(cfg.wait_secs, 3.0);
    assert_eq!(cfg.goto, None);
    let cfg = CdpCaptureConfig::new(
        "ws://127.0.0.1:9222",
        "out.har",
        Some("https://example.com".to_string()),
        Some(1.0),
        &["click:#go"],
    )
    .unwrap();
    assert_eq!(cfg.goto.as_deref(), Some("https://example.com"));
    assert_eq!(cfg.actions.len(), 1);
    assert!(CdpCaptureConfig::new("ws://h", "o.har", None, Some(f64::NAN), &[]).is_err());
    assert!(CdpCaptureConfig::new("ws://h", "o.har", None, Some(-1.0), &[]).is_err());
    assert!(CdpCaptureConfig::new("ws://h", "o.har", None, None, &["bogus:#x"]).is_err());
}

#[test]
fn encode_body_keeps_utf8_and_base64s_binary() {
    let (text, enc) = encode_body("{\"ok\":true}".as_bytes());
    assert_eq!(text, "{\"ok\":true}");
    assert_eq!(enc, None);
    // 0xff 0xfe is not UTF-8: upstream base64-encodes it instead.
    let (text, enc) = encode_body(&[0xff, 0xfe]);
    assert_eq!(text, "//4=");
    assert_eq!(enc, Some("base64"));
    let (text, enc) = encode_body(&[]);
    assert_eq!(text, "");
    assert_eq!(enc, None);
}

#[test]
fn har_entry_matches_upstream_shape() {
    let req = text_request();
    let resp = ObservedResponse {
        status: 200,
        headers: vec![("content-type".to_string(), "application/json".to_string())],
        content_type: "application/json".to_string(),
        body: Some(br#"{"hits":[]}"#.to_vec()),
    };
    let entry = build_har_entry(&req, Some(&resp));
    assert_eq!(entry["_resourceType"], "xhr");
    assert_eq!(entry["request"]["method"], "POST");
    assert_eq!(entry["request"]["url"], "https://api.example.com/search?q=x");
    assert_eq!(entry["request"]["queryString"], serde_json::json!([]));
    assert_eq!(
        entry["request"]["postData"],
        serde_json::json!({"mimeType": "application/json", "text": "{\"q\":\"x\"}"})
    );
    assert_eq!(entry["response"]["status"], 200);
    assert_eq!(entry["response"]["content"]["mimeType"], "application/json");
    assert_eq!(entry["response"]["content"]["text"], "{\"hits\":[]}");
    assert!(entry["response"]["content"].get("encoding").is_none());
}

#[test]
fn har_entry_marks_binary_body_and_empty_post() {
    let req = ObservedRequest {
        resource_type: "other".to_string(),
        method: "GET".to_string(),
        url: "https://example.com/logo.png".to_string(),
        headers: Vec::new(),
        post_data: None,
    };
    let resp = ObservedResponse {
        status: 200,
        headers: Vec::new(),
        content_type: "image/png".to_string(),
        body: Some(vec![0xff, 0xfe]),
    };
    let entry = build_har_entry(&req, Some(&resp));
    assert_eq!(entry["response"]["content"]["encoding"], "base64");
    assert_eq!(entry["response"]["content"]["text"], "//4=");
    assert_eq!(entry["request"]["postData"], serde_json::json!({}));
}

#[test]
fn har_entry_without_response_uses_status_zero() {
    let req = text_request();
    let entry = build_har_entry(&req, None);
    assert_eq!(entry["response"]["status"], 0);
    assert_eq!(entry["response"]["headers"], serde_json::json!([]));
    assert_eq!(entry["response"]["content"]["text"], "");
    assert_eq!(entry["response"]["content"]["mimeType"], "");
    // A `resp.body()` failure also maps to empty text with no encoding.
    let failed = ObservedResponse {
        status: 500,
        headers: Vec::new(),
        content_type: "text/plain".to_string(),
        body: None,
    };
    let entry = build_har_entry(&req, Some(&failed));
    assert_eq!(entry["response"]["status"], 500);
    assert_eq!(entry["response"]["content"]["text"], "");
    assert!(entry["response"]["content"].get("encoding").is_none());
}

#[test]
fn har_envelope_carries_version_and_creator() {
    let log = build_har_log(vec![serde_json::json!({"a": 1})]);
    assert_eq!(log["log"]["version"], HAR_VERSION);
    assert_eq!(log["log"]["version"], "1.2");
    assert_eq!(log["log"]["creator"]["name"], CREATOR_NAME);
    assert_eq!(log["log"]["creator"]["name"], "har_capture_cdp");
    assert_eq!(log["log"]["creator"]["version"], CREATOR_VERSION);
    assert_eq!(log["log"]["entries"].as_array().unwrap().len(), 1);
    assert_eq!(NETWORK_IDLE_TIMEOUT_MS, 15_000);
}

#[test]
fn run_actions_runs_in_order_and_swallows_idle_failures() {
    let mut driver = RecordingDriver::ok();
    driver.idle_fails = true;
    let actions = [
        parse_action_spec("goto:https://example.com").unwrap(),
        parse_action_spec("fill:#q:hi").unwrap(),
        parse_action_spec("click:#go").unwrap(),
    ];
    run_actions(&mut driver, &actions).unwrap();
    assert_eq!(
        driver.calls,
        vec!["goto:https://example.com", "fill:#q:hi", "click:#go"]
    );
    assert_eq!(driver.idle_calls, 3);
}

#[test]
fn run_actions_aborts_before_flush_on_first_failure() {
    let mut driver = RecordingDriver::ok();
    driver.fail_on_click = Some("#go".to_string());
    let actions = [
        parse_action_spec("fill:#q:hi").unwrap(),
        parse_action_spec("click:#go").unwrap(),
    ];
    let err = run_actions(&mut driver, &actions).unwrap_err();
    assert_eq!(err, HarCaptureCdpError::Driver("click failed".to_string()));
    // Only the actions before the failure ran: the caller must not flush a HAR.
    assert_eq!(driver.calls, vec!["fill:#q:hi"]);
}
