//! Parity oracles for `scripts/releases/channel_build.py` @ `a6d60ed`.
//!
//! Upstream coverage: `tests/scripts/test_release_channel_build.py` — the
//! dispatch names the channel and binds the pushed source, the missing
//! default branch is refused without dispatch, the disposable scope is opt-in
//! and lease-bound, and the release parser keeps the plain one-off dispatch
//! while routing channel flags through `validate_arguments`. Extra tests below
//! pin the validators (`validate_name`, `validate_repository`,
//! `require_commit`), bundle-env gating, branding, the publish/dry-run split,
//! maintainer and namespace gates, bootstrap input shape (including the
//! `utf-8-sig` BOM), and every `validate_arguments` refusal — same upstream
//! table, no new behavior.

use std::collections::BTreeMap;

use hermes_tools::releases_channel_build as m;
use serde_json::json;

fn bundle_env(pairs: &[(&str, Option<&str>)]) -> BTreeMap<String, Option<String>> {
    pairs
        .iter()
        .map(|(key, value)| {
            (
                key.to_string(),
                value.map(std::string::ToString::to_string),
            )
        })
        .collect()
}

fn channel_args() -> m::ChannelCliArgs {
    m::ChannelCliArgs {
        channel: Some("custom-branch".to_string()),
        build_commit: Some("main".to_string()),
        ..m::ChannelCliArgs::default()
    }
}

#[test]
fn dispatch_names_channel_and_binds_exact_commit() {
    let env = bundle_env(&[("HERMES_PREVIEW_FULL_CONNECTORS", Some("1"))]);
    let command = m::dispatch_command(
        "custom-branch",
        &"a".repeat(40),
        "example/hermes-agent",
        "main",
        Some(&env),
        "preview",
    )
    .unwrap();
    assert!(command.contains(&"desktop-bundled-release.yml".to_string()));
    assert!(command.contains(&"channel=custom-branch".to_string()));
    assert!(command.contains(&format!("build_commit={}", "a".repeat(40))));
    assert!(command.iter().any(|value| value.starts_with("bundle_env=")));
    let flag = command.iter().find(|value| value.starts_with("bundle_env=")).unwrap();
    assert_eq!(flag, r#"bundle_env={"HERMES_PREVIEW_FULL_CONNECTORS": "1"}"#);
    let ref_index = command.iter().position(|value| value == "--ref").unwrap();
    assert_eq!(command[ref_index + 1], "main");
    assert!(!command.iter().any(|value| value.starts_with("branding=")));
}

#[test]
fn dispatch_stable_branding_appends_branding_flag() {
    let command = m::dispatch_command(
        "custom-branch",
        &"b".repeat(40),
        "example/hermes-agent",
        "main",
        None,
        "stable",
    )
    .unwrap();
    assert!(command.contains(&"branding=stable".to_string()));
}

#[test]
fn dispatch_refuses_bad_name_branding_repository_commit_and_branch() {
    let env = BTreeMap::new();
    assert_eq!(
        m::dispatch_command("bad/name", &"a".repeat(40), "example/hermes-agent", "main", Some(&env), "preview",)
            .unwrap_err(),
        m::ChannelBuildError::InvalidChannelName
    );
    assert_eq!(
        m::dispatch_command("ok", &"a".repeat(40), "example/hermes-agent", "main", Some(&env), "beta",)
            .unwrap_err(),
        m::ChannelBuildError::UnknownBranding("beta".to_string())
    );
    assert_eq!(
        m::dispatch_command("ok", &"a".repeat(40), "not a repo", "main", Some(&env), "preview")
            .unwrap_err(),
        m::ChannelBuildError::InvalidRepository
    );
    assert_eq!(
        m::dispatch_command("ok", "short", "example/hermes-agent", "main", Some(&env), "preview")
            .unwrap_err(),
        m::ChannelBuildError::InvalidCommit
    );
    assert_eq!(
        m::dispatch_command("ok", &"a".repeat(40), "example/hermes-agent", "", Some(&env), "preview")
            .unwrap_err(),
        m::ChannelBuildError::MissingDefaultBranch
    );
    assert_eq!(
        m::dispatch_command("ok", &"a".repeat(40), "example/hermes-agent", "-main", Some(&env), "preview")
            .unwrap_err(),
        m::ChannelBuildError::MissingDefaultBranch
    );
}

#[test]
fn prepare_build_dry_run_returns_command_without_dispatch() {
    let commit = "c".repeat(40);
    let mut calls: Vec<Vec<String>> = Vec::new();
    let mut dispatch = |command: Vec<String>| calls.push(command);
    let dry = m::prepare_build(
        "custom-branch",
        &commit,
        "1.2.3",
        "example/hermes-agent",
        "main",
        Some(bundle_env(&[("HERMES_PREVIEW_FULL_CONNECTORS", Some("1"))])),
        "preview",
        false,
        &mut dispatch,
    )
    .unwrap();
    assert!(calls.is_empty());
    assert_eq!(dry.channel, "custom-branch");
    assert_eq!(dry.commit, commit);
    assert_eq!(dry.source_version, "1.2.3");
    assert_eq!(dry.branding, "preview");
    assert_eq!(dry.repository, "example/hermes-agent");
    assert!(dry.command.contains(&"desktop-bundled-release.yml".to_string()));
}

#[test]
fn prepare_build_publish_dispatches_exact_dry_run_command() {
    let commit = "d".repeat(40);
    let options = || {
        (
            "custom-branch",
            commit.clone(),
            "1.2.3",
            "example/hermes-agent",
            "main",
            Some(bundle_env(&[("HERMES_PREVIEW_FULL_CONNECTORS", Some("1"))])),
            "preview",
        )
    };
    let mut dry_calls: Vec<Vec<String>> = Vec::new();
    let dry = {
        let (name, commit, version, repo, branch, env, branding) = options();
        let mut dispatch = |command: Vec<String>| dry_calls.push(command);
        m::prepare_build(name, &commit, version, repo, branch, env, branding, false, &mut dispatch)
            .unwrap()
    };
    assert!(dry_calls.is_empty());
    let mut calls: Vec<Vec<String>> = Vec::new();
    let admitted = {
        let (name, commit, version, repo, branch, env, branding) = options();
        let mut dispatch = |command: Vec<String>| calls.push(command);
        m::prepare_build(name, &commit, version, repo, branch, env, branding, true, &mut dispatch)
            .unwrap()
    };
    assert_eq!(calls, vec![dry.command.clone()]);
    assert_eq!(admitted.commit, dry.commit);
}

#[test]
fn prepare_build_refuses_missing_default_branch_without_dispatch() {
    let mut dispatched = false;
    let mut dispatch = |_: Vec<String>| dispatched = true;
    let error = m::prepare_build(
        "invalid-controller",
        &"a".repeat(40),
        "1.2.3",
        "example/hermes-agent",
        "",
        None,
        "preview",
        true,
        &mut dispatch,
    )
    .unwrap_err();
    assert_eq!(error, m::ChannelBuildError::MissingDefaultBranch);
    assert!(!dispatched);
}

#[test]
fn channel_and_repository_names_follow_upstream_rules() {
    for name in ["custom-branch", "a", "abc123", "x-1-y-2"] {
        assert!(m::validate_name(name).is_ok(), "{name}");
    }
    for name in ["", "bad/name", "UPPER", "-lead", "trail-", "two--hyphens", "under_score", &"a".repeat(33), "con", "com1", "lpt9"] {
        assert_eq!(m::validate_name(name), Err(m::ChannelBuildError::InvalidChannelName), "{name}");
    }
    assert!(m::validate_repository("example/hermes-agent").is_ok());
    assert!(m::validate_repository("A1-_x/Y2.-_z").is_ok());
    for repo in ["", "nonslash", "bad repo/x", "/lead", "trail/", "a/b/c", "-a/b", "a/-b"] {
        assert_eq!(m::validate_repository(repo), Err(m::ChannelBuildError::InvalidRepository), "{repo}");
    }
    assert!(m::require_commit(&"a".repeat(40)).is_ok());
    assert_eq!(
        m::require_commit("short"),
        Err(m::ChannelBuildError::InvalidCommit)
    );
    assert_eq!(
        m::require_commit(&"A".repeat(40)),
        Err(m::ChannelBuildError::InvalidCommit)
    );
}

#[test]
fn bundle_env_allows_only_named_non_nul_values() {
    let mut values = BTreeMap::new();
    values.insert("HERMES_PREVIEW_FULL_CONNECTORS".to_string(), Some("1".to_string()));
    values.insert("HERMES_HOME".to_string(), None);
    assert!(m::validate_bundle_env(&values).is_ok());
    let mut bad_name = BTreeMap::new();
    bad_name.insert("X".to_string(), Some("y".to_string()));
    assert_eq!(
        m::validate_bundle_env(&bad_name),
        Err(m::ChannelBuildError::BadBundleEnvName("X".to_string()))
    );
    let mut bad_value = BTreeMap::new();
    bad_value.insert("HERMES_HOME".to_string(), Some("a\0b".to_string()));
    assert_eq!(
        m::validate_bundle_env(&bad_value),
        Err(m::ChannelBuildError::BadBundleEnvValue("HERMES_HOME".to_string()))
    );
    assert_eq!(
        m::parse_bundle_assignments(&["NAME".to_string()], &[]).unwrap_err(),
        m::ChannelBuildError::BundleEnvNoEquals
    );
    assert_eq!(
        m::parse_bundle_assignments(&["HERMES_HOME=a".to_string(), "HERMES_HOME=b".to_string()], &[]).unwrap_err(),
        m::ChannelBuildError::DuplicateBundleEnv("HERMES_HOME".to_string())
    );
    assert_eq!(
        m::parse_bundle_assignments(&["HERMES_HOME=a".to_string()], &["HERMES_HOME".to_string()]).unwrap_err(),
        m::ChannelBuildError::DuplicateBundleEnv("HERMES_HOME".to_string())
    );
}

#[test]
fn bundle_env_json_uses_python_separators_and_null() {
    let env = bundle_env(&[
        ("HERMES_PREVIEW_FULL_CONNECTORS", Some("1")),
        ("HERMES_HOME", None),
    ]);
    assert_eq!(
        m::bundle_env_json(&env),
        r#"{"HERMES_HOME": null, "HERMES_PREVIEW_FULL_CONNECTORS": "1"}"#
    );
}

#[test]
fn channel_specific_dirs_claim_the_four_owned_names() {
    let mut env = bundle_env(&[("HERMES_PREVIEW_FULL_CONNECTORS", Some("1"))]);
    m::apply_channel_specific_data_dirs(&mut env, "custom-branch");
    assert_eq!(
        env.get("HERMES_DATA_DIR_SUFFIX"),
        Some(&Some("-channel-build-custom-branch".to_string()))
    );
    for key in ["HERMES_HOME", "HERMES_DESKTOP_USER_DATA_DIR", "HERMES_SHARED_AUTH_DIR"] {
        assert_eq!(env.get(key), Some(&None), "{key}");
    }
    assert_eq!(
        env.get("HERMES_PREVIEW_FULL_CONNECTORS"),
        Some(&Some("1".to_string()))
    );
}

#[test]
fn maintainer_gate_matches_upstream_permission_table() {
    assert!(m::authorize_maintainer("create", "write").is_ok());
    assert!(m::authorize_maintainer("bootstrap", "maintain").is_ok());
    assert!(m::authorize_maintainer("bootstrap", "admin").is_ok());
    assert_eq!(
        m::authorize_maintainer("create", "read"),
        Err(m::ChannelBuildError::NotMaintainer)
    );
    assert_eq!(
        m::authorize_maintainer("bootstrap", "write"),
        Err(m::ChannelBuildError::BootstrapNotAuthorized)
    );
}

#[test]
fn disposable_scope_is_opt_in_and_lease_bound() {
    assert!(m::check_disposable_namespace(None, "789", None).is_ok());
    assert!(m::check_disposable_namespace(Some(""), "789", Some("456")).is_ok());
    assert_eq!(
        m::check_disposable_namespace(Some("ci-disposable/456/123"), "789", Some("456")),
        Err(m::ChannelBuildError::DisposableNamespaceMismatch)
    );
    assert!(m::check_disposable_namespace(
        Some("ci-disposable/456/123"),
        "456",
        Some("456")
    )
    .is_ok());
}

#[test]
fn bootstrap_input_requires_a_list_of_records() {
    let rows = m::parse_bootstrap_input(r#"[{"record": {"name": "a"}, "manifest": null}]"#).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].record, json!({"name": "a"}));
    assert_eq!(rows[0].manifest, None);
    let bom_rows = m::parse_bootstrap_input("\u{FEFF}[]").unwrap();
    assert!(bom_rows.is_empty());
    assert_eq!(
        m::parse_bootstrap_input(r#"{"record": {}}"#).unwrap_err(),
        m::ChannelBuildError::BadBootstrapShape
    );
    assert_eq!(
        m::parse_bootstrap_input(r#"[{}]"#).unwrap_err(),
        m::ChannelBuildError::BadBootstrapShape
    );
    assert!(m::parse_bootstrap_input("not json").is_err());
}

#[test]
fn validate_args_routes_channel_ops_and_refuses_mixed_modes() {
    assert_eq!(m::validate_channel_args(&channel_args()), Ok(true));
    let mut branding_only = m::ChannelCliArgs {
        branding: "stable".to_string(),
        build_commit: Some("main".to_string()),
        ..m::ChannelCliArgs::default()
    };
    assert!(format!("{}", m::validate_channel_args(&branding_only).unwrap_err()).contains("--branding requires --channel"));
    branding_only.channel = Some("unknown-name".to_string());
    assert_eq!(m::validate_channel_args(&branding_only), Ok(true));

    let bundle_without_channel = m::ChannelCliArgs {
        channels: true,
        bundle_env: vec!["X=y".to_string()],
        ..m::ChannelCliArgs::default()
    };
    assert!(format!("{}", m::validate_channel_args(&bundle_without_channel).unwrap_err())
        .contains("--bundle-env and --bundle-unset require --build-commit"));

    let channel_without_commit = m::ChannelCliArgs {
        channel: Some("unknown-name".to_string()),
        ..m::ChannelCliArgs::default()
    };
    assert!(format!("{}", m::validate_channel_args(&channel_without_commit).unwrap_err())
        .contains("--channel requires --build-commit"));

    let retire_without_floor = m::ChannelCliArgs {
        retire_channel: Some("old".to_string()),
        ..m::ChannelCliArgs::default()
    };
    assert!(format!("{}", m::validate_channel_args(&retire_without_floor).unwrap_err())
        .contains("--retire-channel requires --to and --minimum-version"));

    let both_ops = m::ChannelCliArgs {
        channels: true,
        retire_channel: Some("old".to_string()),
        to: Some("new".to_string()),
        minimum_version: Some("1.2.3".to_string()),
        ..m::ChannelCliArgs::default()
    };
    assert!(format!("{}", m::validate_channel_args(&both_ops).unwrap_err())
        .contains("mutually exclusive"));

    let retirement_only = m::ChannelCliArgs {
        to: Some("new".to_string()),
        ..m::ChannelCliArgs::default()
    };
    assert!(format!("{}", m::validate_channel_args(&retirement_only).unwrap_err())
        .contains("Retirement options require --retire-channel"));

    let plain = m::ChannelCliArgs::default();
    assert_eq!(m::validate_channel_args(&plain), Ok(false));

    let mixed = m::ChannelCliArgs {
        channels: true,
        canary: true,
        ..m::ChannelCliArgs::default()
    };
    assert!(format!("{}", m::validate_channel_args(&mixed).unwrap_err())
        .contains("cannot be combined with release/tag operations"));

    let conflict = m::ChannelCliArgs {
        channel: Some("custom-branch".to_string()),
        build_commit: Some("main".to_string()),
        bundle_env: vec!["HERMES_HOME=/tmp/x".to_string()],
        channel_specific_data_dirs: true,
        ..m::ChannelCliArgs::default()
    };
    let message = format!("{}", m::validate_channel_args(&conflict).unwrap_err());
    assert!(message.contains("--channel-specific-data-dirs conflicts with:"));
    assert!(message.contains("--bundle-env HERMES_HOME"));
}
