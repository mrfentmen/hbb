//! Parity oracles for `scripts/releases/channel_disposable.py` @ `a6d60ed`.
//!
//! Upstream has no dedicated test file for this module; every case below is
//! derived from the module's own branches and error strings (probe gates,
//! receiver scope, `allocate()` env gating, receiver construction, outputs
//! and summary), plus the `release_channels` / `job_groups` / `bundle_env` /
//! `r2_scope` contracts it directly relies on.

use std::collections::BTreeMap;

use hermes_tools::channel_disposable::{
    build_prefix, build_receiver_bundle, build_receiver_request, build_summary, canonical_json,
    channel_key, channel_public_base_for_env, check_probe_allocation, check_probe_read,
    check_probe_readback, check_probe_scope, check_stale_write_accepted, decode_bundle_env,
    disposable_scope_prefix, format_github_output, output_entries, package_versions,
    parse_jobs, require_commit_build_sha, require_receiver_scope, require_run,
    resolve_allocation, selects_all, sha256_hex, validate_name, validate_public_base,
    validate_scope_prefix, PROTECTED_DISPOSABLE_NAMES,
};
use serde_json::{json, Value};

fn err_msg<T>(r: Result<T, hermes_tools::channel_disposable::ChannelDisposableError>) -> String {
    match r {
        Ok(_) => panic!("expected error"),
        Err(e) => e.to_string(),
    }
}

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

// ── naming ──────────────────────────────────────────────────────────────

#[test]
fn validate_name_accepts_simple() {
    assert_eq!(validate_name("preview-1").unwrap(), "preview-1");
}

#[test]
fn validate_name_rejects_bad_shapes() {
    for bad in ["", "UPPER", "has space", "-lead", "trail-", "a--b", "con", "com1", "lpt9"] {
        assert_eq!(err_msg(validate_name(bad)), "Invalid channel name", "{bad}");
    }
    assert_eq!(err_msg(validate_name(&"a".repeat(33))), "Invalid channel name");
}

#[test]
fn channel_key_and_build_prefix() {
    assert_eq!(channel_key("stable").unwrap(), "releases/channels/stable.json");
    assert_eq!(err_msg(channel_key("BAD")), "Invalid channel name");
    assert_eq!(
        build_prefix("0123456789abcdef0123456789abcdef").unwrap(),
        "releases/channel-builds/0123456789abcdef0123456789abcdef/"
    );
    assert_eq!(err_msg(build_prefix("xyz")), "Invalid build ID");
}

#[test]
fn protected_names_are_the_upstream_four() {
    assert_eq!(PROTECTED_DISPOSABLE_NAMES, &["ci-cas-probe", "stable", "canary", "main"]);
}

// ── run / commit ────────────────────────────────────────────────────────

#[test]
fn require_run_accepts_and_rejects() {
    assert_eq!(require_run("123").unwrap(), "123");
    for bad in ["", "0", "0123", "abc", "1-2", &"1".repeat(21)] {
        assert_eq!(err_msg(require_run(bad)), "Disposable R2 run must be <run-id>", "{bad}");
    }
}

#[test]
fn require_commit_build_sha_shape() {
    let good = "a".repeat(40);
    assert_eq!(require_commit_build_sha(&good).unwrap(), good);
    assert_eq!(
        err_msg(require_commit_build_sha(&"A".repeat(40))),
        "Commit builds require an exact full 40-character SHA"
    );
    assert_eq!(
        err_msg(require_commit_build_sha("abc")),
        "Commit builds require an exact full 40-character SHA"
    );
}

#[test]
fn package_versions_match_upstream() {
    assert_eq!(
        package_versions(1).unwrap(),
        ("0.0.1".to_string(), "0.0.1.0".to_string())
    );
    assert_eq!(
        package_versions(65537).unwrap(),
        ("0.0.65537".to_string(), "0.1.1.0".to_string())
    );
    assert_eq!(err_msg(package_versions(0)), "Invalid sequence");
}

// ── canonical json / sha ────────────────────────────────────────────────

#[test]
fn canonical_json_sorts_compact_ensure_ascii_newline() {
    let v: Value = serde_json::from_str(r#"{"b":1,"a":[2,1]}"#).unwrap();
    assert_eq!(canonical_json(&v), b"{\"a\":[2,1],\"b\":1}\n".to_vec());
    let snow: Value = json!({"s": "☃"});
    assert_eq!(canonical_json(&snow), b"{\"s\":\"\\u2603\"}\n".to_vec());
}

#[test]
fn sha256_hex_matches_hashlib() {
    // `echo -n hello | sha256sum`
    assert_eq!(
        sha256_hex(b"hello"),
        "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
    );
}

// ── bundle env ──────────────────────────────────────────────────────────

#[test]
fn decode_bundle_env_empty_and_valid() {
    assert!(decode_bundle_env("").unwrap().is_empty());
    let got = decode_bundle_env(r#"{"HERMES_HOME":"/tmp/x"}"#).unwrap();
    assert_eq!(got.get("HERMES_HOME").unwrap().as_deref(), Some("/tmp/x"));
    let nulled = decode_bundle_env(r#"{"HERMES_HOME":null}"#).unwrap();
    assert_eq!(nulled.get("HERMES_HOME").unwrap(), &None);
}

#[test]
fn decode_bundle_env_rejects() {
    assert_eq!(
        err_msg(decode_bundle_env("not json")),
        "Bundle environment must be a JSON object"
    );
    assert_eq!(
        err_msg(decode_bundle_env("[1,2]")),
        "Bundle environment must be a JSON object"
    );
    assert_eq!(
        err_msg(decode_bundle_env(r#"{"NOPE":"x"}"#)),
        "Bundle environment name is not permitted: NOPE"
    );
    assert_eq!(
        err_msg(decode_bundle_env(r#"{"HERMES_HOME":42}"#)),
        "Bundle environment value for HERMES_HOME must be a string without NUL or null"
    );
}

// ── job groups ──────────────────────────────────────────────────────────

#[test]
fn parse_jobs_none_selects_all() {
    let selected = parse_jobs(None).unwrap();
    assert!(selected.values().all(|v| *v));
    assert!(selects_all(None).unwrap());
}

#[test]
fn selects_all_partial_is_false() {
    assert!(!selects_all(Some("darwin-arm64")).unwrap());
    assert!(selects_all(Some(
        "darwin-arm64,win32-arm64,win32-x64,win32-bundle,linux-x64,linux-arm64,termux"
    ))
    .unwrap());
}

#[test]
fn parse_jobs_rejects_bad_inputs() {
    assert!(err_msg(parse_jobs(Some(""))).starts_with("jobs must name at least one group: "));
    assert_eq!(err_msg(parse_jobs(Some("darwin-arm64,"))), "jobs contains an empty group name");
    assert_eq!(err_msg(parse_jobs(Some("nope"))), "unknown job group: nope");
    assert_eq!(
        err_msg(parse_jobs(Some("darwin-arm64,darwin-arm64"))),
        "duplicate job group: darwin-arm64"
    );
}

// ── scope / public base ─────────────────────────────────────────────────

#[test]
fn disposable_scope_prefix_shapes() {
    assert_eq!(disposable_scope_prefix("", "99").unwrap(), "");
    assert_eq!(
        disposable_scope_prefix("123", "456").unwrap(),
        "ci-disposable/456/123/"
    );
    assert_eq!(
        err_msg(disposable_scope_prefix("0", "456")),
        "Disposable R2 run must be <run-id>"
    );
    assert_eq!(
        err_msg(disposable_scope_prefix("123", "0")),
        "Disposable R2 requires the GitHub repository ID"
    );
    validate_scope_prefix("ci-disposable/456/123/").unwrap();
    assert_eq!(
        err_msg(validate_scope_prefix("ci-disposable/0/123/")),
        "Invalid disposable R2 namespace"
    );
    assert_eq!(
        err_msg(validate_scope_prefix("prod/123/")),
        "Invalid disposable R2 namespace"
    );
}

#[test]
fn public_base_validation_and_selection() {
    assert_eq!(
        validate_public_base("https://example.com/a/").unwrap(),
        "https://example.com/a"
    );
    assert_eq!(err_msg(validate_public_base("http://example.com/x")), "Invalid channel archive authority");
    assert_eq!(
        validate_public_base("http://127.0.0.1:8080/x").unwrap(),
        "http://127.0.0.1:8080/x"
    );
    // Disposable selection appends the namespace.
    assert_eq!(
        channel_public_base_for_env(Some("https://cdn.example.com/r"), "ci-disposable/1/2/", None).unwrap(),
        "https://cdn.example.com/r/ci-disposable/1/2"
    );
    assert_eq!(
        err_msg(channel_public_base_for_env(None, "ci-disposable/1/2/", None)),
        "Disposable channels require the configured R2 public root"
    );
    assert_eq!(
        err_msg(channel_public_base_for_env(Some("https://h/x/ci-disposable/1/2"), "ci-disposable/1/2/", None)),
        "Configured R2 public root must not contain a disposable namespace"
    );
    assert_eq!(
        err_msg(channel_public_base_for_env(
            Some("https://cdn.example.com/r"),
            "ci-disposable/1/2/",
            Some("https://other.example.com/r/ci-disposable/1/2")
        )),
        "Disposable channel archive authority mismatch"
    );
    // Production default mirrors the documented origin.
    assert_eq!(
        channel_public_base_for_env(None, "", None).unwrap(),
        "https://hermes-assets.nousresearch.com"
    );
}

// ── allocate() env gating ───────────────────────────────────────────────

#[test]
fn resolve_allocation_rejects_both_channels() {
    let e = env(&[("DISPOSABLE_CHANNEL", "a"), ("CHANNEL", "b")]);
    assert_eq!(
        err_msg(resolve_allocation(&e)),
        "Choose disposable_channel or channel, not both"
    );
}

#[test]
fn resolve_allocation_disposable_branding_must_be_preview() {
    let e = env(&[("DISPOSABLE_CHANNEL", "prev-1"), ("BRANDING", "stable")]);
    assert_eq!(
        err_msg(resolve_allocation(&e)),
        "Disposable namespaces have no published stable identity to copy"
    );
}

#[test]
fn resolve_allocation_rejects_protected_names() {
    for name in ["ci-cas-probe", "stable", "canary", "main"] {
        let e = env(&[("DISPOSABLE_CHANNEL", name), ("GITHUB_RUN_ID", "123")]);
        assert_eq!(err_msg(resolve_allocation(&e)), "Use a non-protected disposable preview name", "{name}");
    }
}

#[test]
fn resolve_allocation_rejects_reuse_and_partial_jobs() {
    let e = env(&[
        ("DISPOSABLE_CHANNEL", "prev-1"),
        ("GITHUB_RUN_ID", "123"),
        ("CHANNEL_BUILD", "abc"),
    ]);
    assert_eq!(
        err_msg(resolve_allocation(&e)),
        "Allocation cannot reuse a build request or select a storage scope"
    );
    let e = env(&[
        ("DISPOSABLE_CHANNEL", "prev-1"),
        ("GITHUB_RUN_ID", "123"),
        ("JOBS", "darwin-arm64"),
    ]);
    assert_eq!(
        err_msg(resolve_allocation(&e)),
        "Disposable allocation cannot select partial job groups"
    );
}

#[test]
fn resolve_allocation_happy_paths() {
    let plan = resolve_allocation(&env(&[
        ("DISPOSABLE_CHANNEL", "prev-1"),
        ("GITHUB_RUN_ID", "42"),
    ]))
    .unwrap();
    assert_eq!(plan.name, "prev-1");
    assert!(plan.disposable);
    assert_eq!(plan.run, "42");
    assert_eq!(plan.branding, "preview");

    let plan = resolve_allocation(&env(&[("CHANNEL", "preview-x")])).unwrap();
    assert_eq!(plan.name, "preview-x");
    assert!(!plan.disposable);
    assert_eq!(plan.run, "");
}

// ── receiver scope + bundle ─────────────────────────────────────────────

#[test]
fn receiver_scope_requires_disposable_suffix() {
    require_receiver_scope("ci-disposable/1/2/", "https://cdn.example.com/r/ci-disposable/1/2").unwrap();
    assert_eq!(
        err_msg(require_receiver_scope("", "https://cdn.example.com/r")),
        "Receiver candidates require physically disposable storage"
    );
    assert_eq!(
        err_msg(require_receiver_scope("ci-disposable/1/2/", "https://cdn.example.com/r/other")),
        "Receiver candidates require physically disposable storage"
    );
}

fn test_identity() -> Value {
    json!({
        "token": "0123456789abcdef",
        "displayName": "Hermes stable",
        "appId": "ai.hermes.channel.h0123456789abcdef",
        "appNamePascal": "HermesChannelX",
        "artifactNamePascal": "HermesChannelX",
        "cliName": "hermes-stable",
        "windowsExecutableName": "Hermes stable",
        "msixAppIdWithOrg": "NousResearch.HermesChannelX"
    })
}

#[test]
fn receiver_request_build_id_is_content_hash() {
    let commit = "a".repeat(40);
    let req = build_receiver_request(
        1,
        &commit,
        "0.0.0",
        &commit,
        "owner/repo",
        "https://cdn.example.com/r/ci-disposable/1/2",
        &test_identity(),
    )
    .unwrap();
    assert_eq!(req["schema"], json!(1));
    assert_eq!(req["channel"], json!("stable"));
    assert_eq!(req["sequence"], json!(1));
    assert_eq!(req["version"], json!("0.0.1"));
    assert_eq!(req["windowsVersion"], json!("0.0.1.0"));
    assert_eq!(req["releaseTag"], json!("v0.0.1"));
    assert_eq!(req["receiverCandidate"], json!(true));
    // buildId recomputes from the fact set without buildId.
    let mut facts = req.as_object().unwrap().clone();
    let build_id = facts.remove("buildId").unwrap().as_str().unwrap().to_string();
    assert_eq!(build_id.len(), 32);
    let mut recomputed = serde_json::Map::new();
    for (k, v) in facts {
        recomputed.insert(k, v);
    }
    let digest = sha256_hex(&canonical_json(&Value::Object(recomputed)));
    assert_eq!(&digest[..32], build_id);
}

#[test]
fn receiver_bundle_needs_fresh_stable_and_advances_to_3() {
    let commit = "b".repeat(40);
    assert_eq!(
        err_msg(build_receiver_bundle(
            true,
            &commit,
            "0.0.0",
            &commit,
            "owner/repo",
            "https://cdn.example.com/r/ci-disposable/1/2",
            &test_identity()
        )),
        "Receiver allocation requires a fresh disposable stable record"
    );
    let (requests, record) = build_receiver_bundle(
        false,
        &commit,
        "0.0.0",
        &commit,
        "owner/repo",
        "https://cdn.example.com/r/ci-disposable/1/2",
        &test_identity(),
    )
    .unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests["S"]["sequence"], json!(1));
    assert_eq!(requests["T"]["sequence"], json!(2));
    assert_eq!(record["name"], json!("stable"));
    assert_eq!(record["policy"], json!("stable-release"));
    assert_eq!(record["testOnly"], json!(true));
    assert_eq!(record["nextSequence"], json!(3));
    assert!(record["head"].is_null());
}

// ── probe gates ─────────────────────────────────────────────────────────

#[test]
fn probe_gates_match_upstream_messages() {
    assert_eq!(
        err_msg(check_probe_scope("", true)),
        "CAS/CDN probes require the configured disposable namespace"
    );
    assert_eq!(
        err_msg(check_probe_scope("ci-disposable/1/2/", false)),
        "CAS/CDN probes require the configured disposable namespace"
    );
    assert_eq!(err_msg(check_probe_read(false)), "Probe channel disappeared");
    assert_eq!(
        err_msg(check_stale_write_accepted(true)),
        "R2 accepted a stale conditional channel write"
    );
    assert_eq!(
        err_msg(check_probe_allocation(1, 1, true, true)),
        "Disposable channel CAS/list probe failed"
    );
    assert_eq!(
        err_msg(check_probe_allocation(1, 2, false, true)),
        "Disposable channel CAS/list probe failed"
    );
    assert_eq!(
        err_msg(check_probe_allocation(1, 2, true, false)),
        "Disposable channel CAS/list probe failed"
    );
    check_probe_allocation(1, 2, true, true).unwrap();
    assert_eq!(
        err_msg(check_probe_readback(3, 2, false)),
        "Disposable channel public readback differs from allocation"
    );
    assert_eq!(
        err_msg(check_probe_readback(99, 2, true)),
        "Disposable channel public readback differs from allocation"
    );
    check_probe_readback(3, 2, true).unwrap();
}

// ── outputs + summary ───────────────────────────────────────────────────

#[test]
fn outputs_and_summary_match_upstream() {
    let build_id = "0123456789abcdef0123456789abcdef";
    let digest = "f".repeat(64);
    let entries = output_entries(
        build_id,
        &digest,
        "https://cdn.example.com/r/ci-disposable/1/2",
        "2",
        "ci-disposable/1/2/",
    )
    .unwrap();
    let keys: Vec<&str> = entries.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        keys,
        vec!["channel_build", "channel_request_sha256", "public_base", "disposable_run", "storage_prefix"]
    );
    let text = format_github_output(&entries);
    assert!(text.starts_with(&format!("channel_build={build_id}\n")));
    assert!(text.contains("disposable_run=2\n"));
    let summary = build_summary("2", "ci-disposable/1/2/", "", "");
    assert_eq!(
        summary,
        "## Disposable channel allocation\n\nCAS, stale-writer rejection, listing and public readback passed. No native build or production record was published.\n\nStorage prefix: `ci-disposable/1/2/`\n"
    );
    let summary = build_summary("", "", "preview-x", build_id);
    assert_eq!(
        summary,
        format!("## Channel allocation\n\nCreated the channel and allocated this build's immutable request in the production namespace.\n\nChannel: `preview-x` · build `{build_id}`\n")
    );
    // Production outputs omit the disposable pair.
    let entries = output_entries(build_id, &digest, "https://hermes-assets.nousresearch.com", "", "").unwrap();
    assert_eq!(entries.len(), 3);
}
