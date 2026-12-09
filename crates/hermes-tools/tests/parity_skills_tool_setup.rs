//! Parity tests for `tools/skills_tool_setup.py` @ `a6d60ed`, mirroring
//! upstream `tests/tools/test_skills_tool.py`
//! (`TestRequiredEnvironmentVariablesNormalization` and the
//! `_is_env_var_persisted` / secret-capture cases).
//!
//! Tiers follow the crate convention: `unit` for pure coercion helpers,
//! `mock` for the subsystem seams (secret-scope verdicts, capture
//! callbacks, gateway env) that stand in for the upstream `monkeypatch`
//! hooks. Deferred-only paths (plugin `provider_flag`, gateway session
//! context, live `skills_tool` capture slots) are documented in the module
//! and pinned to their fail-soft branches here.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use hermes_tools::skills_tool_setup::{
    _build_setup_note, _capture_required_environment_variables,
    _capture_required_environment_variables_with, _capture_result,
    _get_required_environment_variables, _is_env_var_persisted, _is_env_var_persisted_with,
    _is_gateway_surface, _is_remote_env_backend, RequiredEnvEntry, SecretCaptureCallback,
    SecretScopeVerdict, SkillReadinessStatus, REMOTE_ENV_BACKENDS,
};
use serde_json::{json, Value};

// Env vars are process-global: serialize the env-mutating tests.
static ENV_LOCK: Mutex<()> = Mutex::new(());

/// Holds the env lock for its lifetime and restores every touched variable
/// on drop.
struct EnvGuard {
    _guard: MutexGuard<'static, ()>,
    saved: Vec<(&'static str, Option<String>)>,
}

impl EnvGuard {
    fn lock() -> Self {
        EnvGuard {
            _guard: ENV_LOCK.lock().unwrap(),
            saved: Vec::new(),
        }
    }
    fn set(mut self, key: &'static str, value: &str) -> Self {
        let old = std::env::var(key).ok();
        std::env::set_var(key, value);
        self.saved.push((key, old));
        self
    }
    fn unset(mut self, key: &'static str) -> Self {
        let old = std::env::var(key).ok();
        std::env::remove_var(key);
        self.saved.push((key, old));
        self
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, value) in &self.saved {
            match value {
                Some(v) => std::env::set_var(key, v),
                None => std::env::remove_var(key),
            }
        }
    }
}

fn entry(name: &str) -> RequiredEnvEntry {
    RequiredEnvEntry {
        name: name.to_string(),
        prompt: format!("Enter value for {name}"),
        help: None,
        required_for: None,
        optional: false,
    }
}

fn snapshot(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

// ── required-environment normalization ─────────────────────────────────────

// TIER: unit — new metadata form and legacy prerequisites normalize identically.
// PARITY: test_parses_new_metadata_and_normalizes_legacy_prerequisites @ a6d60ed.
#[test]
fn unit_normalizes_new_metadata_and_legacy_prerequisites() {
    let frontmatter = json!({
        "required_environment_variables": [
            {
                "name": "TENOR_API_KEY",
                "prompt": "Tenor API key",
                "help": "Get a key from https://developers.google.com/tenor",
                "required_for": "full functionality",
            }
        ]
    });
    assert_eq!(
        _get_required_environment_variables(&frontmatter),
        vec![RequiredEnvEntry {
            name: "TENOR_API_KEY".to_string(),
            prompt: "Tenor API key".to_string(),
            help: Some("Get a key from https://developers.google.com/tenor".to_string()),
            required_for: Some("full functionality".to_string()),
            optional: false,
        }]
    );

    let legacy = json!({"prerequisites": {"env_vars": ["TENOR_API_KEY"]}});
    assert_eq!(
        _get_required_environment_variables(&legacy),
        vec![RequiredEnvEntry {
            name: "TENOR_API_KEY".to_string(),
            prompt: "Enter value for TENOR_API_KEY".to_string(),
            help: None,
            required_for: None,
            optional: false,
        }]
    );
}

// TIER: unit — collect_secrets maps env_var/prompt/provider_url, with url
// and setup-help fallbacks.
// PARITY: `_get_required_environment_variables` collect_secrets branch @ a6d60ed.
#[test]
fn unit_collect_secrets_mapping_and_help_fallbacks() {
    let frontmatter = json!({
        "setup": {
            "help": "See https://example.test/setup",
            "collect_secrets": [
                {
                    "env_var": "COLLECT_KEY",
                    "prompt": "Paste key",
                    "provider_url": "https://provider.test",
                },
                {"env_var": "URL_KEY", "url": "https://url.test"},
                {"env_var": "BASIC_KEY"},
            ],
        }
    });
    let got = _get_required_environment_variables(&frontmatter);
    assert_eq!(
        got,
        vec![
            RequiredEnvEntry {
                name: "COLLECT_KEY".to_string(),
                prompt: "Paste key".to_string(),
                help: Some("https://provider.test".to_string()),
                required_for: None,
                optional: false,
            },
            RequiredEnvEntry {
                name: "URL_KEY".to_string(),
                prompt: "Enter value for URL_KEY".to_string(),
                help: Some("https://url.test".to_string()),
                required_for: None,
                optional: false,
            },
            RequiredEnvEntry {
                name: "BASIC_KEY".to_string(),
                prompt: "Enter value for BASIC_KEY".to_string(),
                help: Some("See https://example.test/setup".to_string()),
                required_for: None,
                optional: false,
            },
        ]
    );
}

// TIER: unit — first entry wins, invalid names drop, bare strings and
// env_var fallback work.
// PARITY: `_get_required_environment_variables` dedup/validation loop @ a6d60ed.
#[test]
fn unit_dedup_first_wins_and_invalid_names_drop() {
    let frontmatter = json!({
        "required_environment_variables": [
            {"name": "DUP_KEY", "prompt": "First prompt"},
            {"name": "DUP_KEY", "prompt": "Second prompt"},
            {"name": "123BAD"},
            {"name": "HAS SPACE"},
            {"name": "DASH-ED"},
            {"name": ""},
            "BARE_KEY",
            {"env_var": "FALLBACK_KEY"},
            {"name": "OPT_KEY", "optional": true, "required_for": "gifs"},
            {"name": "OPT_STR", "optional": "yes"},
            {"name": "OPT_ZERO", "optional": 0},
            {"name": "BLANK_RF", "required_for": "   "},
        ],
        "prerequisites": {"env_vars": ["DUP_KEY", "LEGACY_KEY"]},
    });
    let got = _get_required_environment_variables(&frontmatter);
    let names: Vec<&str> = got.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "DUP_KEY",
            "BARE_KEY",
            "FALLBACK_KEY",
            "OPT_KEY",
            "OPT_STR",
            "OPT_ZERO",
            "BLANK_RF",
            "LEGACY_KEY",
        ]
    );
    // First wins: neither the duplicate declared entry nor the legacy one
    // replaces the original prompt.
    assert_eq!(got[0].prompt, "First prompt");
    assert_eq!(got[1].prompt, "Enter value for BARE_KEY");
    assert!(got.iter().find(|e| e.name == "OPT_KEY").unwrap().optional);
    // Python truthiness: a non-empty string is truthy even when it says "no".
    assert!(
        got.iter()
            .find(|e| e.name == "OPT_STR")
            .unwrap()
            .optional
    );
    assert!(!got.iter().find(|e| e.name == "OPT_ZERO").unwrap().optional);
    assert_eq!(
        got.iter().find(|e| e.name == "OPT_KEY").unwrap().required_for,
        Some("gifs".to_string())
    );
    assert_eq!(
        got.iter().find(|e| e.name == "BLANK_RF").unwrap().required_for,
        None
    );
}

// TIER: unit — non-object frontmatter and non-dict setup/prerequisites
// contribute nothing instead of raising.
// PARITY: `_get_required_environment_variables` defensive guards @ a6d60ed.
#[test]
fn unit_non_object_shapes_contribute_nothing() {
    assert_eq!(
        _get_required_environment_variables(&json!(["not", "a", "dict"])),
        vec![]
    );
    assert_eq!(_get_required_environment_variables(&json!(null)), vec![]);
    let frontmatter = json!({
        "setup": "not-a-dict",
        "prerequisites": ["not-a-dict"],
        "required_environment_variables": "not-a-list",
    });
    assert_eq!(_get_required_environment_variables(&frontmatter), vec![]);
    // A legacy string env_vars wraps to one item.
    let legacy_string = json!({"prerequisites": {"env_vars": "STR_KEY"}});
    assert_eq!(
        _get_required_environment_variables(&legacy_string),
        vec![entry("STR_KEY")]
    );
}

// ── remote backend table ───────────────────────────────────────────────────

// TIER: unit — built-ins route remote; local/empty/unknown stay local.
// PARITY: `_is_remote_env_backend` @ a6d60ed (plugin registry deferred:
// unknown backends take the `except Exception: return False` branch).
#[test]
fn unit_remote_backend_table() {
    assert_eq!(
        REMOTE_ENV_BACKENDS,
        ["docker", "modal", "ssh", "daytona", "vercel_sandbox"]
    );
    for backend in REMOTE_ENV_BACKENDS {
        assert!(_is_remote_env_backend(backend), "{backend}");
    }
    assert!(!_is_remote_env_backend("local"));
    assert!(!_is_remote_env_backend(""));
    // Unknown backends (incl. future plugins) fail soft until the terminal
    // registry lands.
    assert!(!_is_remote_env_backend("slurm"));
    // Membership is exact, like the upstream frozenset.
    assert!(!_is_remote_env_backend("Docker"));
}

// ── readiness status + setup note ──────────────────────────────────────────

// TIER: unit — wire values match the upstream str enum.
// PARITY: `SkillReadinessStatus` @ a6d60ed.
#[test]
fn unit_readiness_status_wire_values() {
    assert_eq!(SkillReadinessStatus::Available.as_str(), "available");
    assert_eq!(SkillReadinessStatus::SetupNeeded.as_str(), "setup_needed");
    assert_eq!(SkillReadinessStatus::Unsupported.as_str(), "unsupported");
    assert_eq!(SkillReadinessStatus::SetupNeeded.to_string(), "setup_needed");
}

// TIER: unit — note only for SETUP_NEEDED, with missing list and help.
// PARITY: `_build_setup_note` @ a6d60ed.
#[test]
fn unit_build_setup_note_branches() {
    let missing = vec!["A_KEY".to_string(), "B_KEY".to_string()];
    assert_eq!(
        _build_setup_note(&SkillReadinessStatus::Available, &missing, None),
        None
    );
    assert_eq!(
        _build_setup_note(&SkillReadinessStatus::Unsupported, &missing, None),
        None
    );
    assert_eq!(
        _build_setup_note(&SkillReadinessStatus::SetupNeeded, &missing, None),
        Some("Setup needed before using this skill: missing A_KEY, B_KEY.".to_string())
    );
    assert_eq!(
        _build_setup_note(&SkillReadinessStatus::SetupNeeded, &[], None),
        Some("Setup needed before using this skill: missing required prerequisites.".to_string())
    );
    assert_eq!(
        _build_setup_note(
            &SkillReadinessStatus::SetupNeeded,
            &missing,
            Some("See https://example.test/setup"),
        ),
        Some(
            "Setup needed before using this skill: missing A_KEY, B_KEY. \
             See https://example.test/setup"
                .to_string()
        )
    );
    // Empty help is falsy upstream: no trailing space.
    assert_eq!(
        _build_setup_note(&SkillReadinessStatus::SetupNeeded, &missing, Some("")),
        Some("Setup needed before using this skill: missing A_KEY, B_KEY.".to_string())
    );
}

// ── capture result + env persistence ───────────────────────────────────────

// TIER: unit — result shape carries the three upstream keys.
// PARITY: `_capture_result` @ a6d60ed.
#[test]
fn unit_capture_result_shape() {
    let result = _capture_result(vec!["K".to_string()], true, Some("hint".to_string()));
    assert_eq!(result.missing_names, vec!["K".to_string()]);
    assert!(result.setup_skipped);
    assert_eq!(result.gateway_setup_hint, Some("hint".to_string()));
    let empty = _capture_result(Vec::new(), false, None);
    assert!(empty.missing_names.is_empty());
    assert!(!empty.setup_skipped);
    assert_eq!(empty.gateway_setup_hint, None);
}

// TIER: unit — snapshot hit is decisive, empty snapshot values count as missing.
// PARITY: test_empty_env_file_value_is_treated_as_missing (snapshot half) @ a6d60ed.
#[test]
fn unit_persisted_snapshot_hit_and_empty() {
    let snap = snapshot(&[("FILLED_FILE_KEY", "x"), ("EMPTY_FILE_KEY", "")]);
    assert!(_is_env_var_persisted("FILLED_FILE_KEY", &snap));
    assert!(!_is_env_var_persisted("EMPTY_FILE_KEY", &snap));
}

// TIER: mock — snapshot wins over the process env; a miss degrades to a
// plain env read (the upstream non-multiplexed path).
// PARITY: test_empty_env_file_value_is_treated_as_missing (env half) @ a6d60ed.
#[test]
fn mock_persisted_snapshot_precedence_and_env_fallback() {
    let _env = EnvGuard::lock()
        .set("HBB_FILLED_KEY", "value")
        .set("HBB_EMPTY_HOST_KEY", "")
        .set("HBB_PRECEDENCE_KEY", "from-process");
    assert!(_is_env_var_persisted("HBB_FILLED_KEY", &snapshot(&[])));
    assert!(!_is_env_var_persisted("HBB_EMPTY_HOST_KEY", &snapshot(&[])));
    assert!(!_is_env_var_persisted("HBB_DEFINITELY_MISSING_KEY", &snapshot(&[])));
    // Snapshot hit wins even when the process env disagrees.
    assert!(!_is_env_var_persisted(
        "HBB_PRECEDENCE_KEY",
        &snapshot(&[("HBB_PRECEDENCE_KEY", "")]),
    ));
    assert!(_is_env_var_persisted(
        "HBB_DEFINITELY_MISSING_KEY",
        &snapshot(&[("HBB_DEFINITELY_MISSING_KEY", "snap")]),
    ));
}

// TIER: mock — scoped vault values satisfy the requirement; an unscoped
// multiplex turn stays fail-closed even when the process env has the key.
// PARITY: test_active_profile_secret_scope_satisfies_requirement and
// test_unscoped_multiplex_requirement_does_not_read_process_environment @ a6d60ed.
#[test]
fn mock_persisted_scoped_vault_and_unscoped() {
    let _env = EnvGuard::lock().set("HBB_OTHER_PROFILE_KEY", "other-profile-value");
    let empty = snapshot(&[]);
    assert!(_is_env_var_persisted_with(
        "VAULT_SKILL_API_KEY",
        &empty,
        &|_| SecretScopeVerdict::Value("vault-value".to_string()),
    ));
    assert!(!_is_env_var_persisted_with(
        "VAULT_SKILL_API_KEY",
        &empty,
        &|_| SecretScopeVerdict::Value(String::new()),
    ));
    assert!(!_is_env_var_persisted_with(
        "HBB_OTHER_PROFILE_KEY",
        &empty,
        &|_| SecretScopeVerdict::Unscoped,
    ));
    assert!(_is_env_var_persisted_with(
        "HBB_OTHER_PROFILE_KEY",
        &empty,
        &|_| SecretScopeVerdict::Absent,
    ));
}

// ── gateway surface ────────────────────────────────────────────────────────

// TIER: mock — HERMES_GATEWAY_SESSION marks the surface; the in-turn
// session-context flag is a deferred gateway-lane seam.
// PARITY: `_is_gateway_surface` (env half) @ a6d60ed.
#[test]
fn mock_gateway_surface_env_flag() {
    {
        let _env = EnvGuard::lock().unset("HERMES_GATEWAY_SESSION");
        assert!(!_is_gateway_surface());
    }
    {
        let _env = EnvGuard::lock().set("HERMES_GATEWAY_SESSION", "1");
        assert!(_is_gateway_surface());
    }
}

// ── secret capture ─────────────────────────────────────────────────────────

// TIER: mock — empty missing list short-circuits without touching callbacks.
// PARITY: `_capture_required_environment_variables` early return @ a6d60ed.
#[test]
fn mock_capture_empty_missing_short_circuits() {
    let calls = Cell::new(0);
    let cb = |_: &str, _: &str, _: &Value| -> Result<Value, String> {
        calls.set(calls.get() + 1);
        Ok(json!({"success": true}))
    };
    let result = _capture_required_environment_variables_with(
        "skill",
        &[],
        Some(&cb as &SecretCaptureCallback),
        None,
        false,
        false,
        None,
    );
    assert!(result.missing_names.is_empty());
    assert!(!result.setup_skipped);
    assert_eq!(result.gateway_setup_hint, None);
    assert_eq!(calls.get(), 0);
}

// TIER: mock — no callback returns the missing list; gateway non-interactive
// surfaces get the hint instead.
// PARITY: `_capture_required_environment_variables` no-callback branches @ a6d60ed.
#[test]
fn mock_capture_no_callback_branches() {
    let missing = vec![entry("MISSING_ONE"), entry("MISSING_TWO")];
    // Plain CLI: missing list passes through.
    let plain = _capture_required_environment_variables_with(
        "skill",
        &missing,
        None,
        None,
        false,
        false,
        None,
    );
    assert_eq!(
        plain.missing_names,
        vec!["MISSING_ONE".to_string(), "MISSING_TWO".to_string()]
    );
    assert!(!plain.setup_skipped);
    assert_eq!(plain.gateway_setup_hint, None);
    // Non-interactive gateway surface: hint override wins.
    let hinted = _capture_required_environment_variables_with(
        "skill",
        &missing,
        None,
        None,
        true,
        false,
        Some("gateway says no".to_string()),
    );
    assert_eq!(
        hinted.missing_names,
        vec!["MISSING_ONE".to_string(), "MISSING_TWO".to_string()]
    );
    assert!(!hinted.setup_skipped);
    assert_eq!(hinted.gateway_setup_hint, Some("gateway says no".to_string()));
    // Interactive gateway surface: prompted like the CLI.
    let interactive = _capture_required_environment_variables_with(
        "skill",
        &missing,
        None,
        None,
        true,
        true,
        Some("gateway says no".to_string()),
    );
    assert_eq!(interactive.gateway_setup_hint, None);
    assert_eq!(interactive.missing_names.len(), 2);
    // Default fallback names the hermes .env (upstream except-path text).
    let fallback = _capture_required_environment_variables_with(
        "skill",
        &missing,
        None,
        None,
        true,
        false,
        None,
    );
    let hint = fallback.gateway_setup_hint.expect("fallback hint");
    assert!(hint.contains("/.env"), "{hint}");
    assert!(hint.contains(&hermes_constants::display_hermes_home()), "{hint}");
}

// TIER: mock — callback verdicts decide the remaining list; metadata carries
// skill_name plus help/required_for; turn callback wins over stored.
// PARITY: `_capture_required_environment_variables` prompt loop @ a6d60ed.
#[test]
fn mock_capture_callback_verdicts_and_metadata() {
    let seen: RefCell<Vec<Value>> = RefCell::new(Vec::new());
    let cb = |name: &str, _: &str, metadata: &Value| -> Result<Value, String> {
        seen.borrow_mut().push(metadata.clone());
        match name {
            "GOOD_KEY" => Ok(json!({"success": true})),
            "PENDING_KEY" => Ok(json!({"success": true, "skipped": true})),
            "FAIL_KEY" => Err("store unavailable".to_string()),
            _ => Ok(json!(true)),
        }
    };
    let missing = vec![
        RequiredEnvEntry {
            name: "GOOD_KEY".to_string(),
            prompt: "Good".to_string(),
            help: Some("Get one here".to_string()),
            required_for: Some("full functionality".to_string()),
            optional: false,
        },
        entry("PENDING_KEY"),
        entry("FAIL_KEY"),
        entry("WEIRD_KEY"),
    ];
    let result = _capture_required_environment_variables_with(
        "gif-search",
        &missing,
        Some(&cb as &SecretCaptureCallback),
        None,
        false,
        false,
        None,
    );
    assert_eq!(
        result.missing_names,
        vec![
            "PENDING_KEY".to_string(),
            "FAIL_KEY".to_string(),
            "WEIRD_KEY".to_string(),
        ]
    );
    assert!(result.setup_skipped);
    assert_eq!(result.gateway_setup_hint, None);
    let seen = seen.borrow();
    assert_eq!(seen.len(), 4);
    assert_eq!(seen[0]["skill_name"], json!("gif-search"));
    assert_eq!(seen[0]["help"], json!("Get one here"));
    assert_eq!(seen[0]["required_for"], json!("full functionality"));
    assert_eq!(seen[1]["skill_name"], json!("gif-search"));
    assert!(seen[1].get("help").is_none());
}

// TIER: mock — all captured means nothing skipped.
// PARITY: setup_skipped flag @ a6d60ed.
#[test]
fn mock_capture_all_captured_means_nothing_skipped() {
    let cb = |_: &str, _: &str, _: &Value| -> Result<Value, String> {
        Ok(json!({"success": 1}))
    };
    // Python truthiness: any truthy success (even 1) counts.
    let result = _capture_required_environment_variables_with(
        "skill",
        &[entry("ONLY_KEY")],
        Some(&cb as &SecretCaptureCallback),
        None,
        false,
        false,
        None,
    );
    assert!(result.missing_names.is_empty());
    assert!(!result.setup_skipped);
}

// TIER: mock — turn-scoped callback wins over the stored module callback.
// PARITY: `_turn_secret_capture` precedence @ a6d60ed.
#[test]
fn mock_capture_turn_callback_wins_over_stored() {
    let turn = |_: &str, _: &str, _: &Value| -> Result<Value, String> {
        Ok(json!({"success": true}))
    };
    let stored = |_: &str, _: &str, _: &Value| -> Result<Value, String> {
        Ok(json!({"success": false, "skipped": true}))
    };
    let result = _capture_required_environment_variables_with(
        "skill",
        &[entry("ONLY_KEY")],
        Some(&turn as &SecretCaptureCallback),
        Some(&stored as &SecretCaptureCallback),
        false,
        false,
        None,
    );
    assert!(result.missing_names.is_empty());
}

// TIER: mock — production wrapper routes gateway env to the hint path.
// PARITY: `_capture_required_environment_variables` env wiring @ a6d60ed.
#[test]
fn mock_capture_wrapper_gateway_env_wiring() {
    let missing = vec![entry("WRAPPED_KEY")];
    {
        let _env = EnvGuard::lock()
            .set("HERMES_GATEWAY_SESSION", "1")
            .unset("HERMES_INTERACTIVE");
        let hinted = _capture_required_environment_variables("skill", &missing);
        assert_eq!(hinted.missing_names, vec!["WRAPPED_KEY".to_string()]);
        assert!(hinted.gateway_setup_hint.is_some());
    }

    {
        let _env = EnvGuard::lock()
            .set("HERMES_GATEWAY_SESSION", "1")
            .set("HERMES_INTERACTIVE", "1");
        let interactive = _capture_required_environment_variables("skill", &missing);
        assert_eq!(interactive.gateway_setup_hint, None);
        assert_eq!(interactive.missing_names, vec!["WRAPPED_KEY".to_string()]);
    }

    {
        let _env = EnvGuard::lock().unset("HERMES_GATEWAY_SESSION");
        let plain = _capture_required_environment_variables("skill", &missing);
        assert_eq!(plain.gateway_setup_hint, None);
        assert_eq!(plain.missing_names, vec!["WRAPPED_KEY".to_string()]);
    }
}
