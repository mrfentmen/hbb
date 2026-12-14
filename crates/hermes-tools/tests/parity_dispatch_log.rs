//! Parity oracles for `scripts/releases/dispatch_log.py` @ a6d60ed.
//!
//! Upstream: `tests/scripts/test_dispatch_log.py` (12 tests). The pre-build
//! workflow-step test (workflow YAML env forwarding) is omitted: this repo has
//! no `desktop-bundled-release.yml` and tests never read source files. The
//! process-environment `main()` test becomes a direct [`report`] call with an
//! explicit env map (same output, no global env). `parse_assignments` is not
//! ported (it belongs to `bundle_env`); the round-trip case builds the same
//! baked map literally.
//!
//! No executable check is run by the agent: `cargo test` is deferred to CI.

use std::collections::{BTreeMap, HashMap};

use hermes_tools::dispatch_log::{
    channel_dispatch_command, command_flags, describe, receipt_shape, receipt_tag, release_command,
    report, shlex_join, tagless_dispatch_command, ALL_JOBS,
};

const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const REPOSITORY: &str = "fixture-owner/fixture-repo";
const BRANCH: &str = "main";

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    let mut base = HashMap::new();
    base.insert("GITHUB_REPOSITORY".to_string(), REPOSITORY.to_string());
    base.insert("GITHUB_REF".to_string(), format!("refs/heads/{BRANCH}"));
    base.insert("GITHUB_SHA".to_string(), SHA.to_string());
    base.insert("GITHUB_RUN_ID".to_string(), "35629258153".to_string());
    base.insert("GITHUB_RUN_ATTEMPT".to_string(), "1".to_string());
    base.insert("GITHUB_ACTOR".to_string(), "ethernet8023".to_string());
    base.insert("DEFAULT_BRANCH".to_string(), BRANCH.to_string());
    base.insert("TAG".to_string(), String::new());
    base.insert("BUILD_COMMIT".to_string(), String::new());
    base.insert("CHANNEL".to_string(), String::new());
    base.insert("DISPOSABLE_CHANNEL".to_string(), String::new());
    base.insert("DISPOSABLE_RECEIVERS".to_string(), "false".to_string());
    base.insert("RELEASE_PHASE".to_string(), String::new());
    base.insert("UPLOAD_RELEASE".to_string(), "false".to_string());
    base.insert("JOBS".to_string(), ALL_JOBS.to_string());
    base.insert("TERMUX_UPGRADE_FROM_TAG".to_string(), String::new());
    base.insert("BUNDLE_ENV_JSON".to_string(), "{}".to_string());
    base.insert("R2_DISPOSABLE_RUN".to_string(), String::new());
    for (k, v) in pairs {
        base.insert((*k).to_string(), (*v).to_string());
    }
    base
}

fn baked_map(pairs: &[(&str, Option<&str>)]) -> BTreeMap<String, Option<String>> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), v.map(str::to_string)))
        .collect()
}

// --- printed command is the dispatcher command -----------------------------

#[test]
fn printed_channel_command_matches_dispatcher() {
    let values = env(&[("BUILD_COMMIT", SHA), ("CHANNEL", "magic-test")]);
    let expected =
        channel_dispatch_command("magic-test", SHA, REPOSITORY, BRANCH, None, "preview")
            .expect("dispatcher command");
    let text = report(&values).expect("report");
    assert!(text.contains("kind: channel"), "{text}");
    assert!(
        text.contains(&format!("workflow: {}", shlex_join(&expected))),
        "{text}"
    );
    let flags = command_flags(&describe(values.clone()).expect("facts"));
    assert!(
        text.contains(&format!(
            "release.py: {}",
            shlex_join(
                &["python", "scripts/release.py", "--publish", "--remote", "<remote>"]
                    .iter()
                    .map(|s| (*s).to_string())
                    .chain(flags)
                    .collect::<Vec<_>>()
            )
        )),
        "{text}"
    );
    assert!(!text.contains("--branding stable"), "{text}");
    assert!(
        text.contains("receipt: v<version>+channel.<run-created-utc>.35629258153"),
        "{text}"
    );
    let facts_line = text
        .lines()
        .find(|l| l.starts_with("facts: "))
        .expect("facts line");
    let facts: serde_json::Value =
        serde_json::from_str(facts_line.trim_start_matches("facts: ")).expect("facts json");
    assert_eq!(facts["run_id"], "35629258153");
    assert_eq!(facts["bundle_env"], serde_json::json!({}));
}

#[test]
fn printed_channel_command_carries_stable_branding() {
    let values = env(&[
        ("BUILD_COMMIT", SHA),
        ("CHANNEL", "magic-test"),
        ("BRANDING", "stable"),
    ]);
    let expected =
        channel_dispatch_command("magic-test", SHA, REPOSITORY, BRANCH, None, "stable")
            .expect("dispatcher command");
    let text = report(&values).expect("report");
    assert!(
        text.contains(&format!("workflow: {}", shlex_join(&expected))),
        "{text}"
    );
    assert!(text.contains("--branding stable"), "{text}");
}

#[test]
fn printed_channel_command_carries_bundle_env() {
    let bundle_json = serde_json::json!({"HERMES_DATA_DIR_SUFFIX": "-test", "HERMES_HOME": null})
        .to_string()
        .replace(":null", ": null")
        .replace("\":\"", "\": \"");
    let values = env(&[
        ("BUILD_COMMIT", SHA),
        ("CHANNEL", "magic-test"),
        ("BUNDLE_ENV_JSON", bundle_json.as_str()),
    ]);
    let baked = baked_map(&[
        ("HERMES_DATA_DIR_SUFFIX", Some("-test")),
        ("HERMES_HOME", None),
    ]);
    let expected = channel_dispatch_command(
        "magic-test",
        SHA,
        REPOSITORY,
        BRANCH,
        Some(&baked),
        "preview",
    )
    .expect("dispatcher command");
    let text = report(&values).expect("report");
    assert!(
        text.contains(&format!("workflow: {}", shlex_join(&expected))),
        "{text}"
    );
    let facts_line = text
        .lines()
        .find(|l| l.starts_with("facts: "))
        .expect("facts line");
    let facts: serde_json::Value =
        serde_json::from_str(facts_line.trim_start_matches("facts: ")).expect("facts json");
    assert_eq!(
        facts["bundle_env"],
        serde_json::json!({"HERMES_DATA_DIR_SUFFIX": "-test", "HERMES_HOME": null})
    );
}

// --- unrecreatable dispatches name the kind and no command ------------------

#[test]
fn canary_with_upload_has_no_replay_but_keeps_kind() {
    let text = env(&[
        ("TAG", "v0.1.0-canary.20260921120000"),
        ("UPLOAD_RELEASE", "true"),
    ]);
    let text = report(&text).expect("report");
    assert!(
        text.contains("release.py: this dispatch is not a release.py --build-commit run"),
        "{text}"
    );
    assert!(!text.contains("workflow: "), "{text}");
    assert!(
        text.contains("receipt: this dispatch writes no post-build receipt tag"),
        "{text}"
    );
    assert!(!text.contains("kind: unknown"), "{text}");
}

#[test]
fn stable_candidate_has_no_replay_but_keeps_kind() {
    let text = report(&env(&[("TAG", "v0.1.0"), ("RELEASE_PHASE", "candidate")]))
        .expect("report");
    assert!(text.contains("kind: stable-candidate"), "{text}");
    assert!(
        text.contains("release.py: this dispatch is not a release.py --build-commit run"),
        "{text}"
    );
    assert!(!text.contains("workflow: "), "{text}");
    assert!(
        text.contains("receipt: this dispatch writes no post-build receipt tag"),
        "{text}"
    );
}

#[test]
fn stable_publish_has_no_replay_but_keeps_kind() {
    let text =
        report(&env(&[("TAG", "v0.1.0"), ("RELEASE_PHASE", "publish")])).expect("report");
    assert!(text.contains("kind: stable-publish"), "{text}");
    assert!(
        text.contains("release.py: this dispatch is not a release.py --build-commit run"),
        "{text}"
    );
    assert!(!text.contains("workflow: "), "{text}");
    assert!(
        text.contains("receipt: this dispatch writes no post-build receipt tag"),
        "{text}"
    );
}

#[test]
fn disposable_channel_has_no_replay_but_keeps_kind() {
    let text = report(&env(&[
        ("DISPOSABLE_CHANNEL", "probe"),
        ("BUILD_COMMIT", SHA),
        ("R2_DISPOSABLE_RUN", "99"),
    ]))
    .expect("report");
    assert!(text.contains("kind: channel"), "{text}");
    assert!(
        text.contains("release.py: this dispatch is not a release.py --build-commit run"),
        "{text}"
    );
    assert!(!text.contains("workflow: "), "{text}");
    assert!(
        text.contains("receipt: this dispatch writes no post-build receipt tag"),
        "{text}"
    );
}

// --- tagless commit from main: no replay, no receipt -------------------------

#[test]
fn tagless_commit_from_main_has_no_replay_and_no_receipt() {
    for extra in [
        vec![],
        vec![("JOBS", "termux")],
        vec![("BUNDLE_ENV_JSON", "{\"HERMES_HOME\": null}")],
    ] {
        let mut pairs: Vec<(&str, &str)> = vec![("BUILD_COMMIT", SHA)];
        pairs.extend(extra);
        let text = report(&env(&pairs)).expect("report");
        assert!(text.contains("kind: commit"), "{text}");
        assert!(text.contains("a tagless commit build"), "{text}");
        assert!(text.contains("from main"), "{text}");
        assert!(!text.contains("workflow: "), "{text}");
        assert!(
            text.contains("receipt: this dispatch writes no post-build receipt tag"),
            "{text}"
        );
    }
}

// --- tagless commit off main: prints the dispatcher command ------------------

#[test]
fn tagless_commit_off_main_prints_replay() {
    for bundle in ["{}", "{\"HERMES_HOME\": null, \"HERMES_DATA_DIR_SUFFIX\": \"-t\"}"] {
        let values = env(&[
            ("BUILD_COMMIT", SHA),
            ("DEFAULT_BRANCH", "develop"),
            ("GITHUB_REF", "refs/heads/develop"),
            ("BUNDLE_ENV_JSON", bundle),
        ]);
        let text = report(&values).expect("report");
        let baked: BTreeMap<String, Option<String>> = if bundle == "{}" {
            BTreeMap::new()
        } else {
            baked_map(&[
                ("HERMES_HOME", None),
                ("HERMES_DATA_DIR_SUFFIX", Some("-t")),
            ])
        };
        let expected = tagless_dispatch_command(
            SHA,
            REPOSITORY,
            "develop",
            if baked.is_empty() { None } else { Some(&baked) },
        )
        .expect("tagless command");
        assert!(
            text.contains(&format!("workflow: {}", shlex_join(&expected))),
            "{text}"
        );
        let flags = command_flags(&describe(values.clone()).expect("facts"));
        assert!(
            text.contains(&format!(
                "release.py: {}",
                shlex_join(
                    &["python", "scripts/release.py", "--publish", "--remote", "<remote>"]
                        .iter()
                        .map(|s| (*s).to_string())
                        .chain(flags)
                        .collect::<Vec<_>>()
                )
            )),
            "{text}"
        );
        assert!(
            text.contains("receipt: this dispatch writes no post-build receipt tag"),
            "{text}"
        );
    }
    // A job subset is not what release.py sends.
    let subset = env(&[
        ("BUILD_COMMIT", SHA),
        ("DEFAULT_BRANCH", "develop"),
        ("GITHUB_REF", "refs/heads/develop"),
        ("JOBS", "termux"),
    ]);
    assert!(!report(&subset).expect("report").contains("workflow: "));
}

// --- partial-jobs channel: receipt but no release command --------------------

#[test]
fn partial_jobs_channel_has_receipt_but_no_command() {
    for jobs in ["termux", "darwin-arm64,win32-x64"] {
        let text = report(&env(&[
            ("BUILD_COMMIT", SHA),
            ("CHANNEL", "magic-test"),
            ("JOBS", jobs),
        ]))
        .expect("report");
        assert!(
            text.contains("release.py: this dispatch is not a release.py --build-commit run"),
            "{text}"
        );
        assert!(
            text.contains("receipt: v<version>+channel.<run-created-utc>.35629258153"),
            "{text}"
        );
    }
}

// --- unreadable jobs value is reported, not raised ----------------------------

#[test]
fn unreadable_jobs_value_is_reported_not_raised() {
    let text = report(&env(&[("BUILD_COMMIT", SHA), ("JOBS", "mac,mac")])).expect("report");
    assert!(text.contains("a tagless commit build"), "{text}");
    assert!(!text.contains("workflow: "), "{text}");
    assert!(text.contains("\"jobs\": \"mac,mac\""), "{text}");
}

// --- malformed commit is reported without a replay -----------------------------

#[test]
fn malformed_commit_off_main_has_no_replay() {
    let text = report(&env(&[
        ("BUILD_COMMIT", "not-a-sha"),
        ("DEFAULT_BRANCH", "develop"),
    ]))
    .expect("report");
    assert!(!text.contains("workflow: "), "{text}");
    assert!(text.contains("\"build_commit\": \"not-a-sha\""), "{text}");
}

#[test]
fn malformed_commit_with_channel_has_no_replay() {
    let text = report(&env(&[
        ("BUILD_COMMIT", "not-a-sha"),
        ("CHANNEL", "magic-test"),
    ]))
    .expect("report");
    assert!(!text.contains("workflow: "), "{text}");
    assert!(text.contains("\"build_commit\": \"not-a-sha\""), "{text}");
}

// --- report only carries forwarded values --------------------------------------

#[test]
fn report_omits_values_the_workflow_did_not_forward() {
    let text = report(&env(&[("BUILD_COMMIT", SHA)])).expect("report");
    assert!(!text.contains("secret-value-sentinel-9f3c"), "{text}");
}

// --- channel report names the gh workflow command ------------------------------

#[test]
fn channel_report_names_gh_workflow_command() {
    let text = report(&env(&[("BUILD_COMMIT", SHA), ("CHANNEL", "magic-test")])).expect("report");
    assert!(text.contains("kind: channel"), "{text}");
    assert!(text.contains("gh workflow run desktop-bundled-release.yml"), "{text}");
}

// --- bundle env round-trips the cli flags ---------------------------------------

#[test]
fn bundle_env_round_trips_cli_flags() {
    let facts = describe(&env(&[
        ("BUILD_COMMIT", SHA),
        (
            "BUNDLE_ENV_JSON",
            "{\"HERMES_HOME\": null, \"HERMES_SHARED_AUTH_DIR\": \"/shared\"}",
        ),
    ]))
    .expect("facts");
    assert_eq!(
        command_flags(&facts),
        vec![
            "--build-commit".to_string(),
            SHA.to_string(),
            "--bundle-unset".to_string(),
            "HERMES_HOME".to_string(),
            "--bundle-env".to_string(),
            "HERMES_SHARED_AUTH_DIR=/shared".to_string(),
        ]
    );
}

// --- kind classification ----------------------------------------------------------

#[test]
fn describe_classifies_dispatch_kinds() {
    assert_eq!(describe(&env(&[("TAG", "v1.2.3")])).expect("f").kind, "stable");
    assert_eq!(
        describe(&env(&[("TAG", "x-canary.20200101T000000Z")])).expect("f").kind,
        "canary"
    );
    assert_eq!(
        describe(&env(&[("RELEASE_PHASE", "promote")])).expect("f").kind,
        "stable-promote"
    );
    assert_eq!(describe(&env(&[])).expect("f").kind, "unknown");
    assert_eq!(
        describe(&env(&[("CHANNEL", "c"), ("TAG", "v1.2.3")])).expect("f").kind,
        "channel"
    );
}

// --- receipt shape ------------------------------------------------------------------

#[test]
fn receipt_shape_only_for_plain_channel_runs() {
    let facts = describe(&env(&[("BUILD_COMMIT", SHA), ("CHANNEL", "magic-test")])).expect("f");
    assert_eq!(
        receipt_shape(&facts),
        Some("v<version>+channel.<run-created-utc>.35629258153".to_string())
    );
    let commit = describe(&env(&[("BUILD_COMMIT", SHA)])).expect("f");
    assert_eq!(receipt_shape(&commit), None);
    let disposable = describe(&env(&[
        ("BUILD_COMMIT", SHA),
        ("CHANNEL", "magic-test"),
        ("R2_DISPOSABLE_RUN", "99"),
    ]))
    .expect("f");
    assert_eq!(receipt_shape(&disposable), None);
}

#[test]
fn receipt_tag_rejects_bad_inputs() {
    assert!(receipt_tag("stable", "1.2.3", "2000-01-01T00:00:00Z", "35629258153").is_err());
    assert!(receipt_tag("channel", "1.2.3", "not-a-time", "35629258153").is_err());
    assert!(receipt_tag("channel", "1.2.3", "2000-01-01T00:00:00Z", "0").is_err());
    assert_eq!(
        receipt_tag("channel", "1.2.3", "2000-01-01T00:00:00Z", "7").expect("tag"),
        "v1.2.3+channel.20000101T000000Z.7"
    );
}

#[test]
fn release_command_needs_all_jobs_and_no_extras() {
    assert!(
        release_command(&env(&[("BUILD_COMMIT", SHA), ("CHANNEL", "magic-test")]))
            .expect("cmd")
            .is_some()
    );
    assert!(
        release_command(&env(&[
            ("BUILD_COMMIT", SHA),
            ("CHANNEL", "magic-test"),
            ("UPLOAD_RELEASE", "true"),
        ]))
        .expect("cmd")
        .is_none()
    );
    assert!(
        release_command(&env(&[
            ("BUILD_COMMIT", SHA),
            ("CHANNEL", "magic-test"),
            ("TERMUX_UPGRADE_FROM_TAG", "v1.0.0"),
        ]))
        .expect("cmd")
        .is_none()
    );
}
