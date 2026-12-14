//! Parity oracles for `scripts/releases/versioning.py` @ `a6d60ed`.
//!
//! Mirrors `tests/scripts/test_release_version_from_ref.py` @ `a6d60ed`.
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_tools::releases_versioning::{
    attempt_ref, compare, derive_next_version, is_canary_version, marker_ref, next_attempt,
    outstanding_attempts, parse_attempt_ref, parse_marker_ref, published_stable_identity,
    published_stable_version, tag_record, version_from_tag, ChannelFailure, ChannelSnapshot,
};

#[test]
fn final_tag_is_its_version() {
    assert_eq!(version_from_tag("v0.21.5"), Some("0.21.5".to_string()));
}

#[test]
fn non_final_refs_are_not_versions() {
    for tag in [
        "v0.21.5-rc",
        "canary.20260922T001400Z-v0.21.4",
        "v2026.9.21",
        "canary-0.21.4+canary.20260922T001400Z",
        "v0.0.7+channel.20260922T001400Z.98765",
        "v0.0.0+commit.20260922T001400Z.98766",
    ] {
        assert_eq!(version_from_tag(tag), None, "ref {tag}");
    }
}

#[test]
fn attempt_ref_carries_version_and_attempt() {
    assert_eq!(
        parse_attempt_ref("rc.1-v0.21.5"),
        Some(("0.21.5".to_string(), 1))
    );
    assert_eq!(
        parse_attempt_ref("rc.12-v1.0.0"),
        Some(("1.0.0".to_string(), 12))
    );
}

#[test]
fn marker_ref_names_the_attempt_it_clears() {
    assert_eq!(
        parse_marker_ref("abandoned-rc.1-v0.21.5"),
        Some(("0.21.5".to_string(), 1))
    );
    assert_eq!(parse_marker_ref("rc.1-v0.21.5"), None);
}

#[test]
fn attempt_ref_rejects_other_shapes() {
    for tag in [
        "v0.21.5-rc",
        "v0.21.5-rc.1",
        "rc.01-v0.21.5",
        "rc.0-v0.21.5",
        "rc.1-v2026.9.21",
        "v0.21.5",
        "abandoned-rc.1-v0.21.5",
        "rc.1-canary.20260922T001400Z-v0.21.5",
        "rc.1-v0.21",
        "rc.-v0.21.5",
    ] {
        assert_eq!(parse_attempt_ref(tag), None, "ref {tag}");
    }
}

#[test]
fn attempt_and_marker_refs_round_trip() {
    assert_eq!(
        parse_attempt_ref(&attempt_ref("0.21.5", 3).unwrap()),
        Some(("0.21.5".to_string(), 3))
    );
    assert_eq!(
        parse_marker_ref(&marker_ref("0.21.5", 3).unwrap()),
        Some(("0.21.5".to_string(), 3))
    );
}

#[test]
fn attempt_ref_refuses_what_it_could_not_parse() {
    assert!(attempt_ref("2026.9.21", 1).is_err());
    assert!(attempt_ref("0.21.5", 0).is_err());
    assert!(attempt_ref("0.21", 1).is_err());
}

#[test]
fn next_attempt_counts_cleared_attempts_and_skips_other_shapes() {
    let refs = [
        "rc.1-v0.21.5",
        "abandoned-rc.1-v0.21.5",
        "rc.2-v0.21.6",
        "v0.21.5-rc",
        "v2026.9.21",
        "abandoned-rc.4-v0.21.5",
    ];
    assert_eq!(next_attempt("0.21.5", &refs), 2);
    assert_eq!(next_attempt("0.21.6", &refs), 3);
    assert_eq!(next_attempt("0.21.7", &refs), 1);
}

#[test]
fn canary_compares_equal_to_its_stable() {
    assert!(is_canary_version("0.21.4+canary.20260922T001400Z"));
    assert_eq!(
        compare(
            "0.21.4+canary.20260922T001400Z",
            "0.21.4"
        )
        .unwrap(),
        std::cmp::Ordering::Equal
    );
}

#[test]
fn empty_head_seeds_the_line() {
    assert_eq!(derive_next_version(None, "patch").unwrap(), "0.21.6");
    assert_eq!(derive_next_version(None, "minor").unwrap(), "0.22.0");
    assert_eq!(derive_next_version(None, "major").unwrap(), "1.0.0");
}

#[test]
fn published_head_spends_its_version() {
    assert_eq!(
        derive_next_version(Some("0.21.5"), "patch").unwrap(),
        "0.21.6"
    );
}

#[test]
fn validated_protected_stable_head_names_the_canary_base() {
    let resolve = |base: &str, repository: &str, channel: &str| {
        assert_eq!(base, "https://assets.example");
        assert_eq!(repository, "example/hermes-agent");
        assert_eq!(channel, "stable");
        Ok::<ChannelSnapshot, ChannelFailure>(ChannelSnapshot {
            terminal: serde_json::json!({"policy": "stable-release"}),
            manifest: Some(serde_json::json!({
                "request": {"version": "0.21.7", "commit": "a".repeat(40)}
            })),
        })
    };
    let run = |_argv: &[&str]| {
        Ok::<String, hermes_tools::releases_versioning::VersioningError>("[[]]".to_string())
    };
    assert_eq!(
        published_stable_version(
            "example/hermes-agent",
            Some("https://assets.example"),
            resolve,
            run
        )
        .unwrap(),
        "0.21.7"
    );
}

#[test]
fn newer_published_release_outranks_the_protected_head() {
    let resolve = |_base: &str, _repository: &str, _channel: &str| {
        Ok::<ChannelSnapshot, ChannelFailure>(ChannelSnapshot {
            terminal: serde_json::json!({"policy": "stable-release"}),
            manifest: Some(serde_json::json!({
                "request": {"version": "0.21.7", "commit": "a".repeat(40)}
            })),
        })
    };
    let releases = serde_json::json!([
        {"tag_name": "v0.21.8", "draft": false, "prerelease": false},
        {"tag_name": "v0.21.9", "draft": true, "prerelease": false},
        {"tag_name": "canary.20260924T000000Z-v0.21.8", "draft": false, "prerelease": true},
        {"tag_name": "v2026.9.24", "draft": false, "prerelease": false},
    ]);
    let pages = serde_json::to_string(&vec![releases]).unwrap();
    let run = |argv: &[&str]| {
        if argv.len() >= 4 && argv[3] == "--slurp" {
            return Ok::<String, hermes_tools::releases_versioning::VersioningError>(
                pages.clone(),
            );
        }
        assert_eq!(argv.len(), 5);
        assert_eq!(argv[0], "gh");
        assert_eq!(argv[1], "api");
        assert_eq!(argv[3], "--jq");
        assert_eq!(argv[4], ".sha");
        Ok(match argv[2] {
            "repos/example/hermes-agent/commits/v0.21.8" => "b".repeat(40),
            "repos/example/hermes-agent/commits/v0.21.6" => "c".repeat(40),
            other => panic!("unexpected commit lookup {other}"),
        })
    };
    assert_eq!(
        published_stable_identity(
            "example/hermes-agent",
            Some("https://assets.example"),
            resolve,
            run
        )
        .unwrap(),
        ("0.21.8".to_string(), Some("b".repeat(40)))
    );

    let releases = serde_json::json!([
        {"tag_name": "v0.21.6", "draft": false, "prerelease": false},
        {"tag_name": "v0.21.9", "draft": true, "prerelease": false},
        {"tag_name": "canary.20260924T000000Z-v0.21.8", "draft": false, "prerelease": true},
        {"tag_name": "v2026.9.24", "draft": false, "prerelease": false},
    ]);
    let pages = serde_json::to_string(&vec![releases]).unwrap();
    let resolve = |_base: &str, _repository: &str, _channel: &str| {
        Ok::<ChannelSnapshot, ChannelFailure>(ChannelSnapshot {
            terminal: serde_json::json!({"policy": "stable-release"}),
            manifest: Some(serde_json::json!({
                "request": {"version": "0.21.7", "commit": "a".repeat(40)}
            })),
        })
    };
    let run = |argv: &[&str]| {
        if argv.len() >= 4 && argv[3] == "--slurp" {
            return Ok::<String, hermes_tools::releases_versioning::VersioningError>(
                pages.clone(),
            );
        }
        assert_eq!(argv.len(), 5);
        assert_eq!(argv[0], "gh");
        assert_eq!(argv[1], "api");
        assert_eq!(argv[3], "--jq");
        assert_eq!(argv[4], ".sha");
        Ok(match argv[2] {
            "repos/example/hermes-agent/commits/v0.21.8" => "b".repeat(40),
            "repos/example/hermes-agent/commits/v0.21.6" => "c".repeat(40),
            other => panic!("unexpected commit lookup {other}"),
        })
    };
    assert_eq!(
        published_stable_identity(
            "example/hermes-agent",
            Some("https://assets.example"),
            resolve,
            run
        )
        .unwrap(),
        ("0.21.7".to_string(), Some("a".repeat(40)))
    );
}

#[test]
fn outstanding_attempts_is_the_one_shared_predicate() {
    let refs = [
        "rc.1-v0.21.5",
        "abandoned-rc.1-v0.21.5",
        "rc.2-v0.21.5",
        "rc.1-v0.21.6",
        "v0.21.5",
        "rc.1-v0.21.7",
    ];
    let published = ["0.21.6", "0.21.7"];
    let is_published = |version: &str| published.contains(&version);
    assert_eq!(
        outstanding_attempts(&refs, is_published),
        vec![(
            "0.21.5".to_string(),
            2,
            "rc.2-v0.21.5".to_string()
        )]
    );
}

#[test]
fn tag_record_reads_the_record_a_signature_is_appended_to() {
    let record = serde_json::json!({
        "attempt": 19,
        "autopublish": false,
        "claimEpoch": 1790701941,
        "commit": "3".repeat(40),
        "schema": 1,
        "skipBundles": false,
        "skipTests": true,
        "version": "0.21.5",
    });
    let record_text = serde_json::to_string(&record).unwrap();
    assert_eq!(tag_record(&record_text).unwrap(), record);
    for armor in [
        "-----BEGIN SSH SIGNATURE-----",
        "-----BEGIN PGP SIGNATURE-----",
    ] {
        assert_eq!(
            tag_record(&format!("{record_text}\n{armor}\nAAAA\n")).unwrap(),
            record,
            "armor {armor}"
        );
    }
}

#[test]
fn tag_record_refuses_a_message_that_is_not_a_record() {
    assert!(
        tag_record("not a record\n-----BEGIN SSH SIGNATURE-----\nAAAA\n").is_err()
    );
}
