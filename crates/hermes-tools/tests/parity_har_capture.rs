//! Parity oracles for
//! `optional-skills/web-development/har-derived-api-client/scripts/har_capture.py`
//! @ a6d60ed.
//!
//! Upstream has no dedicated test for this script; the observable contract is
//! `run_action`'s `split(":", 2)` dispatch, the `--wait 3.0` default, the
//! `record_har_content="embed"` / `channel="chromium"` capture settings, and
//! the fail-fast loop (a failing action raises before the HAR is flushed).
//! Browser launch itself is an executor seam (no driver in the frozen
//! `Cargo.toml`); these tests cover parsing, config, constants, and the
//! pure run loop with a recording driver defined here in `tests/`.

use hermes_tools::har_capture::{
    Action, HarCaptureConfig, HarCaptureError, PageDriver, BROWSER_CHANNEL,
    DEFAULT_WAIT_SECS, NETWORK_IDLE_TIMEOUT_MS, RECORD_HAR_CONTENT, parse_action_spec,
    run_actions,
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

impl PageDriver for RecordingDriver {
    fn fill(&mut self, selector: &str, text: &str) -> Result<(), HarCaptureError> {
        self.calls.push(format!("fill:{selector}:{text}"));
        Ok(())
    }

    fn press(&mut self, selector: &str, key: &str) -> Result<(), HarCaptureError> {
        self.calls.push(format!("press:{selector}:{key}"));
        Ok(())
    }

    fn click(&mut self, selector: &str) -> Result<(), HarCaptureError> {
        if self.fail_on_click.as_deref() == Some(selector) {
            return Err(HarCaptureError::Driver("click failed".to_string()));
        }
        self.calls.push(format!("click:{selector}"));
        Ok(())
    }

    fn goto(&mut self, url: &str) -> Result<(), HarCaptureError> {
        self.calls.push(format!("goto:{url}"));
        Ok(())
    }

    fn sleep_secs(&mut self, seconds: f64) -> Result<(), HarCaptureError> {
        self.calls.push(format!("sleep:{seconds}"));
        Ok(())
    }

    fn wait_for_network_idle(&mut self) -> Result<(), HarCaptureError> {
        self.idle_calls += 1;
        if self.idle_fails {
            return Err(HarCaptureError::Driver("never idle".to_string()));
        }
        Ok(())
    }
}

#[test]
fn fill_keeps_colons_in_text() {
    assert_eq!(
        parse_action_spec("fill:input[name=q]:a:b").unwrap(),
        Action::Fill {
            selector: "input[name=q]".to_string(),
            text: "a:b".to_string(),
        }
    );
}

#[test]
fn press_parses_selector_and_key() {
    assert_eq!(
        parse_action_spec("press:input:Enter").unwrap(),
        Action::Press {
            selector: "input".to_string(),
            key: "Enter".to_string(),
        }
    );
}

#[test]
fn click_uses_selector_only() {
    assert_eq!(
        parse_action_spec("click:#submit").unwrap(),
        Action::Click {
            selector: "#submit".to_string(),
        }
    );
}

#[test]
fn goto_rejoins_scheme_colon() {
    // "goto:http://example.com/x" splits into 3 parts; upstream rejoins.
    assert_eq!(
        parse_action_spec("goto:http://example.com/x").unwrap(),
        Action::Goto {
            url: "http://example.com/x".to_string(),
        }
    );
}

#[test]
fn goto_without_scheme() {
    assert_eq!(
        parse_action_spec("goto:https://a.test/").unwrap(),
        Action::Goto {
            url: "https://a.test/".to_string(),
        }
    );
}

#[test]
fn sleep_parses_float() {
    assert_eq!(
        parse_action_spec("sleep:2.5").unwrap(),
        Action::Sleep { seconds: 2.5 }
    );
}

#[test]
fn sleep_rejects_non_float() {
    assert_eq!(
        parse_action_spec("sleep:soon").unwrap_err(),
        HarCaptureError::InvalidSleep {
            spec: "sleep:soon".to_string(),
            value: "soon".to_string(),
        }
    );
}

#[test]
fn unknown_action_names_the_spec() {
    let spec = "scroll:#main";
    let err = parse_action_spec(spec).unwrap_err();
    assert_eq!(err, HarCaptureError::UnknownAction(spec.to_string()));
    assert_eq!(err.to_string(), "unknown action: scroll:#main");
}

#[test]
fn short_specs_report_missing_field() {
    for spec in ["fill", "fill:#q", "press:#q", "click", "goto", "sleep"] {
        let err = parse_action_spec(spec).unwrap_err();
        let kind = spec.split(':').next().unwrap();
        assert_eq!(
            err,
            HarCaptureError::MissingField {
                kind: kind.to_string(),
                spec: spec.to_string(),
            },
            "spec {spec:?}"
        );
    }
}

#[test]
fn config_defaults_match_argparse() {
    let cfg = HarCaptureConfig::new("https://a.test/", "out.har", None, false, &[]).unwrap();
    assert_eq!(cfg.wait_secs, DEFAULT_WAIT_SECS);
    assert_eq!(cfg.wait_secs, 3.0);
    assert!(!cfg.headed);
    assert!(cfg.actions.is_empty());
}

#[test]
fn config_parses_actions_in_order() {
    let cfg = HarCaptureConfig::new(
        "https://a.test/",
        "out.har",
        Some(1.0),
        true,
        &["click:#go", "sleep:1"],
    )
    .unwrap();
    assert_eq!(
        cfg.actions,
        vec![
            Action::Click {
                selector: "#go".to_string()
            },
            Action::Sleep { seconds: 1.0 }
        ]
    );
    assert!(cfg.headed);
}

#[test]
fn config_rejects_bad_wait() {
    assert_eq!(
        HarCaptureConfig::new("https://a.test/", "o.har", Some(-1.0), false, &[])
            .unwrap_err(),
        HarCaptureError::InvalidWait(-1.0)
    );
    assert!(matches!(
        HarCaptureConfig::new("https://a.test/", "o.har", Some(f64::NAN), false, &[]).unwrap_err(),
        HarCaptureError::InvalidWait(_)
    ));
}

#[test]
fn config_propagates_bad_action() {
    let err = HarCaptureConfig::new(
        "https://a.test/",
        "o.har",
        None,
        false,
        &["bogus:x"],
    )
    .unwrap_err();
    assert_eq!(err, HarCaptureError::UnknownAction("bogus:x".to_string()));
}

#[test]
fn capture_constants_match_upstream() {
    assert_eq!(RECORD_HAR_CONTENT, "embed");
    assert_eq!(BROWSER_CHANNEL, "chromium");
    assert_eq!(NETWORK_IDLE_TIMEOUT_MS, 15_000);
}

#[test]
fn run_actions_preserves_order_and_swallows_idle_errors() {
    let mut driver = RecordingDriver {
        idle_fails: true,
        ..RecordingDriver::ok()
    };
    let actions = vec![
        Action::Click {
            selector: "#go".to_string(),
        },
        Action::Sleep { seconds: 0.5 },
        Action::Goto {
            url: "https://a.test/next".to_string(),
        },
    ];
    run_actions(&mut driver, &actions).unwrap();
    assert_eq!(
        driver.calls,
        vec![
            "click:#go".to_string(),
            "sleep:0.5".to_string(),
            "goto:https://a.test/next".to_string(),
        ]
    );
    assert_eq!(driver.idle_calls, 3);
}

#[test]
fn run_actions_fails_fast_before_flush() {
    let mut driver = RecordingDriver {
        fail_on_click: Some("#bad".to_string()),
        ..RecordingDriver::ok()
    };
    let actions = vec![
        Action::Click {
            selector: "#bad".to_string(),
        },
        Action::Click {
            selector: "#never".to_string(),
        },
    ];
    let err = run_actions(&mut driver, &actions).unwrap_err();
    assert_eq!(err, HarCaptureError::Driver("click failed".to_string()));
    assert!(driver.calls.is_empty());
}
