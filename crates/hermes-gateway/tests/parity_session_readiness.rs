//! Parity tests for `gateway/session_readiness.py` @ a6d60ed. There is no
//! dedicated upstream test module at this pin; cases come from `readiness`
//! and its two callers (`session_controls.setup_status` /
//! `setup_runtime_check`). Executable checks deferred to CI (RULES §0.1).

use std::collections::HashSet;
use std::fs;
use std::sync::Mutex;

use serde_json::{json, Value};

use hermes_gateway::session_readiness::{
    readiness, resolve_profile_dir_from, valid_profile_name, Actor, Authority, Refusal,
};

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn authority(id: &str) -> Authority {
    Authority {
        profile_id: id.to_string(),
    }
}

fn actor(id: &str) -> Actor {
    Actor {
        capabilities: HashSet::from(["session:create".to_string()]),
        profile_id: id.to_string(),
    }
}

fn no_probe(_runtime: bool, _provider: Option<&str>) -> Result<Value, String> {
    panic!("probe must not run for a refused request")
}

#[test]
fn refuses_actor_without_create_capability_or_wrong_profile() {
    let authority = authority("home");
    let no_capability = Actor {
        capabilities: HashSet::new(),
        profile_id: "home".to_string(),
    };
    assert_eq!(
        readiness(&authority, &no_capability, &json!({}), false, no_probe).unwrap_err(),
        Refusal::PermissionDenied
    );
    let foreign = actor("other-home");
    assert_eq!(
        readiness(&authority, &foreign, &json!({}), false, no_probe).unwrap_err(),
        Refusal::PermissionDenied
    );
}

#[test]
fn invalid_params_refused_before_probe() {
    let authority = authority("home");
    let actor = actor("home");
    let bad = [
        json!([]),
        json!(null),
        json!("profile"),
        json!({"provider": "openrouter"}),
        json!({"unknown": "x"}),
        json!({"profile": 7}),
        json!({"profile": null}),
    ];
    for params in bad {
        assert_eq!(
            readiness(&authority, &actor, &params, false, no_probe).unwrap_err(),
            Refusal::InvalidParams,
            "{params}"
        );
    }
    // The same key is valid for setup.runtime_check only.
    let result = readiness(
        &authority,
        &actor,
        &json!({"provider": "openrouter"}),
        true,
        |runtime, provider| {
            assert!(runtime);
            assert_eq!(provider, Some("openrouter"));
            Ok(json!({"ok": true}))
        },
    )
    .unwrap();
    assert_eq!(result["ok"], true);
}

#[test]
fn profile_scope_must_match_authority_home() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let td = tempfile::TempDir::new().unwrap();
    let root = fs::canonicalize(td.path()).unwrap();
    // SAFETY: ENV_LOCK held for the duration of this test.
    unsafe { std::env::set_var("HERMES_HOME", &root) };

    let named = root.join("profiles").join("dev");
    fs::create_dir_all(&named).unwrap();
    fs::write(named.join(".env"), b"").unwrap();
    let named = fs::canonicalize(&named).unwrap();
    let home = named.to_str().unwrap().to_string();
    let authority = authority(&home);
    let actor = actor(&home);

    let result = readiness(
        &authority,
        &actor,
        &json!({"profile": "dev"}),
        false,
        |runtime, provider| {
            assert!(!runtime);
            assert_eq!(provider, None);
            Ok(json!({"provider_configured": true}))
        },
    )
    .unwrap();
    assert_eq!(result["provider_configured"], true);

    let default = root.to_str().unwrap().to_string();
    let authority = authority(&default);
    let actor = actor(&default);
    let result = readiness(
        &authority,
        &actor,
        &json!({"profile": "default"}),
        false,
        |_, _| Ok(json!({"provider_configured": false})),
    )
    .unwrap();
    assert_eq!(result["provider_configured"], false);

    let foreign = authority(root.join("profiles").join("other").to_str().unwrap());
    let actor = actor(&foreign.profile_id);
    assert_eq!(
        readiness(&foreign, &actor, &json!({"profile": "dev"}), false, no_probe).unwrap_err(),
        Refusal::ProfileMismatch
    );
    assert_eq!(
        readiness(&foreign, &actor, &json!({"profile": "ghost"}), false, no_probe).unwrap_err(),
        Refusal::ProfileMismatch
    );

    unsafe { std::env::remove_var("HERMES_HOME") };
}

#[test]
fn probe_failure_is_reported_not_raised() {
    let authority = authority("home");
    let actor = actor("home");
    let setup = readiness(&authority, &actor, &json!({}), false, |_, _| {
        Err("no provider configured".to_string())
    })
    .unwrap();
    assert_eq!(setup, json!({"ok": false, "error": "no provider configured"}));

    let runtime = readiness(
        &authority,
        &actor,
        &json!({"provider": "openrouter"}),
        true,
        |runtime, provider| {
            assert!(runtime);
            assert_eq!(provider, Some("openrouter"));
            Err("provider resolution failed".to_string())
        },
    )
    .unwrap();
    assert_eq!(
        runtime,
        json!({"ok": false, "error": "provider resolution failed"})
    );

    // Python `params.get('provider') or None`: an empty string is no provider.
    let result = readiness(
        &authority,
        &actor,
        &json!({"profile": "", "provider": ""}),
        true,
        |_, provider| {
            assert_eq!(provider, None);
            Ok(json!({"ok": true}))
        },
    )
    .unwrap();
    assert_eq!(result["ok"], true);
}

#[test]
fn profile_dir_resolution_validates_names_and_liveness() {
    let td = tempfile::TempDir::new().unwrap();
    let root = fs::canonicalize(td.path()).unwrap();

    assert!(valid_profile_name("dev"));
    assert!(valid_profile_name("default"));
    assert!(!valid_profile_name("UPPER"));
    assert!(!valid_profile_name("../escape"));
    assert!(!valid_profile_name("root"));
    assert!(!valid_profile_name(""));
    assert_eq!(resolve_profile_dir_from(&root, "default").unwrap(), root);
    assert!(resolve_profile_dir_from(&root, "dev").is_none());

    let dir = root.join("profiles").join("dev");
    fs::create_dir_all(&dir).unwrap();
    assert!(resolve_profile_dir_from(&root, "dev").is_none(), "no identity");

    fs::write(dir.join("SOUL.md"), b"").unwrap();
    assert_eq!(
        resolve_profile_dir_from(&root, "dev").unwrap(),
        fs::canonicalize(&dir).unwrap()
    );

    let deleted = root.join("profiles").join(".deleted");
    fs::create_dir_all(&deleted).unwrap();
    fs::write(deleted.join("dev"), b"deleted\n").unwrap();
    assert!(resolve_profile_dir_from(&root, "dev").is_none(), "tombstoned");
}
