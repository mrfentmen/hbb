//! Parity oracles for `scripts/releases/commit_build.py` @ `a6d60ed`.
//!
//! Upstream coverage: `tests/scripts/test_release_build_commit.py` (the CLI
//! claims only the resolved remote commit, the dispatch is repository
//! independent, another default branch builds tagless without a claim, bundle
//! env is literal and validated, pushed refs and GitHub origin are required,
//! admission checks trust before publishing outputs) and
//! `tests/ci/test_desktop_release_commit_admission.py` (mixed dispatches are
//! refused before loading repository code, a pushed feature is admitted
//! without switching the checkout, post-build receipts bind kind/commit/run).
//! Extra tests below pin the validators (`require_commit`, `require_pushed`,
//! `version_at`), the controller gates, receipt names, claim and dispatch
//! shapes, bundle-env rules, and commit tag helpers — same upstream table,
//! no new behavior.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use hermes_tools::releases_commit_build as m;
use serde_json::json;

fn sha(fill: char) -> String {
    std::iter::repeat(fill).take(40).collect()
}

fn env_of(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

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

/// Trust environment for `fixture-owner/fixture-repo` on `main`,
/// mirroring the fixture driver in `test_release_build_commit.py`.
fn trust_env(commit: &str) -> HashMap<String, String> {
    env_of(&[
        ("BUILD_COMMIT", commit),
        ("DEFAULT_BRANCH", "main"),
        ("GITHUB_REPOSITORY", "fixture-owner/fixture-repo"),
        ("GITHUB_EVENT_NAME", "workflow_dispatch"),
        ("GITHUB_REF", "refs/heads/main"),
        (
            "GITHUB_WORKFLOW_REF",
            "fixture-owner/fixture-repo/.github/workflows/desktop-bundled-release.yml@refs/heads/main",
        ),
        ("GITHUB_ACTOR", "maintainer"),
        ("GITHUB_SHA", commit),
        ("UPLOAD_RELEASE", "false"),
    ])
}

/// Happy-path git/gh double: permission `write`, one advertised remote
/// containing `commit`, and `1.2.3` at `pyproject.toml`.
fn happy_run(commit: &str) -> impl Fn(&[String]) -> Result<String, m::CommitBuildError> + '_ {
    move |argv: &[String]| {
        let words: Vec<&str> = argv.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["gh", "api", url, "--jq", ".permission"] if url.contains("/permission") => {
                Ok("write".to_string())
            }
            ["git", "ls-remote", _, _, _] => Ok(format!("{commit}\trefs/heads/main\n")),
            ["git", "for-each-ref", _, _, _, _] => Ok(format!("{commit}\n")),
            ["git", "show", _] => {
                Ok("[project]\nname=\"fixture\"\nversion=\"1.2.3\"\n".to_string())
            }
            _ => Err(m::CommitBuildError::Command(format!("unexpected: {argv:?}"))),
        }
    }
}

#[test]
fn require_commit_names_the_exact_sha_rule() {
    assert!(m::require_commit(&sha('a')).is_ok());
    let upper = sha('A');
    let non_hex = format!("{}g", sha('a'));
    let padded = format!(" {}", sha('a'));
    for bad in [
        String::new(),
        "short".to_string(),
        upper,
        non_hex,
        padded,
    ] {
        assert_eq!(
            m::require_commit(&bad),
            Err(m::CommitBuildError::InvalidCommit),
            "{bad:?}"
        );
    }
    assert_eq!(
        format!("{}", m::CommitBuildError::InvalidCommit),
        "Commit builds require an exact full 40-character SHA"
    );
    assert_eq!(m::WORKFLOW, "desktop-bundled-release.yml");
    assert_eq!(m::CONTROLLER_WORKFLOW, "stable-release.yml");
    assert_eq!(m::CONTROLLER_BRANCH, "main");
    assert_eq!(m::CONTROLLER_REF, "refs/heads/main");
    assert_eq!(m::LANES_REVISION, 2);
}

#[test]
fn require_pushed_needs_an_advertised_intersection() {
    let commit = sha('a');
    let run = happy_run(&commit);
    assert!(m::require_pushed(&commit, "origin", &run).is_ok());

    let disjoint = |argv: &[String]| -> Result<String, m::CommitBuildError> {
        let words: Vec<&str> = argv.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["git", "ls-remote", _, _, _] => Ok("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\trefs/heads/main\n"),
            ["git", "for-each-ref", _, _, _, _] => Ok(format!("{commit}\n")),
            _ => Err(m::CommitBuildError::Command(format!("unexpected: {argv:?}"))),
        }
    };
    assert_eq!(
        m::require_pushed(&commit, "origin", &disjoint),
        Err(m::CommitBuildError::NotPushed(commit.clone(), "origin".to_string()))
    );

    let never = |_: &[String]| -> Result<String, m::CommitBuildError> {
        panic!("invalid commit must not run")
    };
    assert_eq!(
        m::require_pushed("short", "origin", &never),
        Err(m::CommitBuildError::InvalidCommit)
    );
}

#[test]
fn version_at_reads_project_version_xyz_only() {
    let commit = sha('a');
    let run = happy_run(&commit);
    assert_eq!(m::version_at(&commit, &run).unwrap(), "1.2.3");

    for body in [
        "[project]\nname=\"fixture\"\nversion=\"1.2\"\n",
        "[project]\nname=\"fixture\"\n",
        "[project]\nname=\"fixture\"\nversion=123\n",
        "no-toml-here\n",
    ] {
        let run = |argv: &[String]| -> Result<String, m::CommitBuildError> {
            if argv.first().map(String::as_str) == Some("git") {
                return Ok(body.to_string());
            }
            Err(m::CommitBuildError::Command(format!("unexpected: {argv:?}")))
        };
        assert_eq!(
            m::version_at(&commit, &run),
            Err(m::CommitBuildError::BadVersion)
        );
    }
    let never = |_: &[String]| -> Result<String, m::CommitBuildError> {
        panic!("must not run")
    };
    assert_eq!(
        m::version_at("short", &never),
        Err(m::CommitBuildError::InvalidCommit)
    );
}

#[test]
fn controller_checks_trust_before_any_maintainer_read() {
    let commit = sha('a');
    // Every mismatch refuses before the first `gh`/`git` call.
    for (key, value) in [
        ("DEFAULT_BRANCH", ""),
        ("GITHUB_REPOSITORY", ""),
        ("GITHUB_EVENT_NAME", "workflow_call"),
        ("GITHUB_REF", "refs/heads/other"),
        (
            "GITHUB_WORKFLOW_REF",
            "fixture-owner/fixture-repo/.github/workflows/other.yml@refs/heads/main",
        ),
    ] {
        let mut env = trust_env(&commit);
        env.insert(key.to_string(), value.to_string());
        let never = |_: &[String]| -> Result<String, m::CommitBuildError> {
            panic!("must not run for {key}")
        };
        assert_eq!(
            m::controller(&env, &commit, &never),
            Err(m::CommitBuildError::BadController),
            "{key}"
        );
    }

    // No actor is a maintainer failure without running.
    let mut env = trust_env(&commit);
    env.insert("GITHUB_ACTOR".to_string(), String::new());
    let never = |_: &[String]| -> Result<String, m::CommitBuildError> {
        panic!("must not run without an actor")
    };
    assert_eq!(
        m::controller(&env, &commit, &never),
        Err(m::CommitBuildError::NotMaintainer)
    );

    // A `read` permission is refused with the permission message.
    let env = trust_env(&commit);
    let read = |argv: &[String]| -> Result<String, m::CommitBuildError> {
        let words: Vec<&str> = argv.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["gh", "api", _, "--jq", ".permission"] => Ok("read".to_string()),
            _ => Err(m::CommitBuildError::Command(format!("unexpected: {argv:?}"))),
        }
    };
    assert_eq!(
        m::controller(&env, &commit, &read),
        Err(m::CommitBuildError::BadPermission)
    );

    // The trusted dispatch is admitted.
    let run = happy_run(&commit);
    let ctrl = m::controller(&env, &commit, &run).unwrap();
    assert_eq!(ctrl.repository, "fixture-owner/fixture-repo");
    assert_eq!(ctrl.default, "main");
}

#[test]
fn admit_refuses_mixed_inputs_before_running() {
    let commit = sha('a');
    let base = trust_env(&commit);
    for extra in [
        ("BUILD_COMMIT", "abc123"),
        ("TAG", "v1.2.3"),
        ("RELEASE_PHASE", "candidate"),
        ("UPLOAD_RELEASE", "true"),
        ("TERMUX_UPGRADE_FROM_TAG", "v1.0.0"),
        ("BUNDLE_ENV_JSON", "[]"),
        ("BUNDLE_ENV_JSON", "{\"X\":1}"),
    ] {
        let mut env = base.clone();
        env.insert(extra.0.to_string(), extra.1.to_string());
        let never = |_: &[String]| -> Result<String, m::CommitBuildError> {
            panic!("mixed input must not run: {extra:?}")
        };
        assert!(m::admit(&env, &never).is_err(), "{extra:?}");
    }
    // The mixed-input message is exact for the tag/release-phase path.
    let mut env = base.clone();
    env.insert("TAG".to_string(), "v1.2.3".to_string());
    let never = |_: &[String]| -> Result<String, m::CommitBuildError> { unreachable!() };
    assert_eq!(
        m::admit(&env, &never),
        Err(m::CommitBuildError::MixedInputs)
    );
}

#[test]
fn admit_binds_sha_channel_and_payload_version() {
    let commit = sha('a');
    let mut env = trust_env(&commit);
    env.insert(
        "BUNDLE_ENV_JSON".to_string(),
        "{\"HERMES_PREVIEW_FULL_CONNECTORS\":\"1\",\"HERMES_HOME\":null}".to_string(),
    );
    let run = happy_run(&commit);
    let admitted = m::admit(&env, &run).unwrap();
    assert_eq!(admitted.sha, commit);
    assert_eq!(admitted.channel, "commit");
    assert_eq!(admitted.payload_version, "1.2.3");
}

#[test]
fn receipt_tag_binds_kind_version_and_run() {
    assert_eq!(
        m::receipt_tag("commit", "0.0.0", "2026-09-22T01:23:45Z", "123").unwrap(),
        "v0.0.0+commit.20260922T012345Z.123"
    );
    assert_ne!(
        m::receipt_tag("commit", "0.0.0", "2026-09-22T01:23:45Z", "124").unwrap(),
        m::receipt_tag("commit", "0.0.0", "2026-09-22T01:23:45Z", "123").unwrap()
    );
    assert_eq!(
        m::receipt_tag("channel", "1.2.3", "2026-09-22T01:23:45Z", "9").unwrap(),
        "v1.2.3+channel.20260922T012345Z.9"
    );
    assert_eq!(
        m::receipt_tag("bogus", "0.0.0", "2026-09-22T01:23:45Z", "123"),
        Err(m::CommitBuildError::BadKindOrVersion)
    );
    assert_eq!(
        m::receipt_tag("commit", "2026.9.24", "2026-09-22T01:23:45Z", "123"),
        Err(m::CommitBuildError::BadKindOrVersion)
    );
    for bad_id in ["0", "0123", "abc", ""] {
        assert_eq!(
            m::receipt_tag("commit", "0.0.0", "2026-09-22T01:23:45Z", bad_id),
            Err(m::CommitBuildError::BadRunId),
            "{bad_id:?}"
        );
    }
    for bad_time in ["not-a-time", "2026-13-45T99:99:99Z"] {
        assert_eq!(
            m::receipt_tag("commit", "0.0.0", bad_time, "123"),
            Err(m::CommitBuildError::BadCreatedAt),
            "{bad_time:?}"
        );
    }
    for shape in [
        "2026-09-22T01:23:45.123Z",
        "2026-09-22T01:23:45+00:00",
        "2026-09-22T01:23:45",
    ] {
        assert_eq!(
            m::receipt_tag("commit", "0.0.0", shape, "123"),
            Err(m::CommitBuildError::BadCreatedAtShape),
            "{shape:?}"
        );
    }
}

#[test]
fn tag_record_reads_through_the_armor_block() {
    let record = m::tag_record("{\"schema\":1}").unwrap();
    assert_eq!(record, json!({"schema": 1}));
    let signed = m::tag_record("{\"schema\":1}\n-----BEGIN PGP SIGNATURE-----\nabc").unwrap();
    assert_eq!(signed, json!({"schema": 1}));
    assert!(m::tag_record("not json").is_err());
}

#[test]
fn claim_message_is_sorted_compact_json() {
    let commit = sha('a');
    let env = bundle_env(&[
        ("HERMES_HOME", None),
        ("HERMES_DATA_DIR_SUFFIX", Some("x")),
    ]);
    let message = m::claim_message(
        "1.2.3",
        &commit,
        &["windows".to_string(), "smoke".to_string()],
        true,
        &env,
    )
    .unwrap();
    assert_eq!(
        message,
        format!(
            "{{\"bundleEnv\":{{\"HERMES_DATA_DIR_SUFFIX\":\"x\",\"HERMES_HOME\":null}},\"commit\":\"{commit}\",\"kind\":\"commit\",\"lanes\":[\"smoke\",\"windows\"],\"lanesRevision\":2,\"requireGreen\":true,\"schema\":1,\"version\":\"1.2.3\"}}"
        )
    );
    assert_eq!(
        m::claim_message("1.2.3", "short", &[], false, &BTreeMap::new()),
        Err(m::CommitBuildError::InvalidCommit)
    );
    let mut bad = BTreeMap::new();
    bad.insert("X".to_string(), Some("y".to_string()));
    assert_eq!(
        m::claim_message("1.2.3", &commit, &[], false, &bad),
        Err(m::CommitBuildError::BadBundleEnvName("X".to_string()))
    );
}

#[test]
fn dispatch_command_runs_stable_release_on_the_claim() {
    let tag = "commit.20260922T012345Z-v1.2.3";
    assert_eq!(
        m::dispatch_command(tag, "fixture-owner/fixture-repo", "main").unwrap(),
        vec![
            "gh".to_string(),
            "workflow".to_string(),
            "run".to_string(),
            "stable-release.yml".to_string(),
            "--ref".to_string(),
            "main".to_string(),
            "--repo".to_string(),
            "fixture-owner/fixture-repo".to_string(),
            "-f".to_string(),
            format!("tag={tag}"),
        ]
    );
    assert_eq!(
        m::dispatch_command("v1.2.3", "r", "main"),
        Err(m::CommitBuildError::NotClaimTag("v1.2.3".to_string()))
    );
    assert_eq!(
        format!("{}", m::CommitBuildError::NotClaimTag("v1.2.3".to_string())),
        "Not a commit build claim tag: 'v1.2.3'"
    );
}

#[test]
fn tagless_dispatch_binds_the_exact_commit() {
    let commit = sha('a');
    let bare = m::tagless_dispatch_command(&commit, "fixture-owner/fixture-repo", "trunk", None)
        .unwrap();
    assert_eq!(
        bare,
        vec![
            "gh".to_string(),
            "workflow".to_string(),
            "run".to_string(),
            "desktop-bundled-release.yml".to_string(),
            "--ref".to_string(),
            "trunk".to_string(),
            "--repo".to_string(),
            "fixture-owner/fixture-repo".to_string(),
            "-f".to_string(),
            format!("build_commit={commit}"),
            "-f".to_string(),
            "tag=".to_string(),
            "-f".to_string(),
            "upload_release=false".to_string(),
            "-f".to_string(),
            "termux_upgrade_from_tag=".to_string(),
        ]
    );
    assert!(!bare.iter().any(|flag| flag.starts_with("bundle_env=")));

    let env = bundle_env(&[("HERMES_DATA_DIR_SUFFIX", Some("x"))]);
    let with_env = m::tagless_dispatch_command(&commit, "r", "trunk", Some(&env)).unwrap();
    assert!(with_env
        .iter()
        .any(|flag| flag == "bundle_env={\"HERMES_DATA_DIR_SUFFIX\": \"x\"}"));
    let empty = BTreeMap::new();
    assert!(
        !m::tagless_dispatch_command(&commit, "r", "trunk", Some(&empty))
            .unwrap()
            .iter()
            .any(|flag| flag.starts_with("bundle_env="))
    );
    assert_eq!(
        m::tagless_dispatch_command("short", "r", "trunk", None),
        Err(m::CommitBuildError::InvalidCommit)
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
        Err(m::CommitBuildError::BadBundleEnvName("X".to_string()))
    );
    let mut bad_value = BTreeMap::new();
    bad_value.insert("HERMES_HOME".to_string(), Some("a\0b".to_string()));
    assert_eq!(
        m::validate_bundle_env(&bad_value),
        Err(m::CommitBuildError::BadBundleEnvValue("HERMES_HOME".to_string()))
    );
    assert_eq!(
        m::parse_bundle_assignments(&["NAME".to_string()], &[]),
        Err(m::CommitBuildError::BundleEnvNoEquals)
    );
    assert_eq!(
        m::parse_bundle_assignments(
            &["HERMES_HOME=a".to_string(), "HERMES_HOME=b".to_string()],
            &[]
        ),
        Err(m::CommitBuildError::DuplicateBundleEnv("HERMES_HOME".to_string()))
    );
    assert_eq!(
        m::parse_bundle_assignments(
            &["HERMES_HOME=a".to_string()],
            &["HERMES_HOME".to_string()]
        ),
        Err(m::CommitBuildError::DuplicateBundleEnv("HERMES_HOME".to_string()))
    );
    assert!(m::decode_bundle_env("").unwrap().is_empty());
    assert_eq!(
        m::decode_bundle_env("[]"),
        Err(m::CommitBuildError::BadBundleEnvShape)
    );
    assert!(m::decode_bundle_env("{\"X\":1}").is_err());
    assert_eq!(
        m::bundle_env_json(&bundle_env(&[
            ("HERMES_PREVIEW_FULL_CONNECTORS", Some("1")),
            ("HERMES_HOME", None),
        ])),
        "{\"HERMES_HOME\": null, \"HERMES_PREVIEW_FULL_CONNECTORS\": \"1\"}"
    );
}

#[test]
fn commit_tags_round_trip_through_date() {
    let tag = m::commit_tag_for_date("1.2.3", "20260922T012345Z").unwrap();
    assert_eq!(tag, "commit.20260922T012345Z-v1.2.3");
    assert!(m::is_commit_tag(&tag));
    assert_eq!(m::commit_timestamp(&tag), Some("20260922T012345Z".to_string()));
    assert!(!m::is_commit_tag("v1.2.3"));
    assert_eq!(m::commit_timestamp("v1.2.3"), None);
    assert_eq!(
        m::commit_tag_for_date("not-a-version", "20260922T012345Z"),
        Err(m::CommitBuildError::BadClaimVersion("not-a-version".to_string()))
    );
    assert_eq!(
        m::commit_tag_for_date("1.2.3", "tomorrow"),
        Err(m::CommitBuildError::BadClaimStamp("tomorrow".to_string()))
    );
    assert_eq!(
        m::commit_tag_for_date("v1.2.3", "20260922T012345Z").unwrap(),
        "commit.20260922T012345Z-v1.2.3"
    );
}

#[test]
fn resolve_revision_refuses_flags_and_resolves_pushed() {
    let commit = sha('a');
    let run = |argv: &[String]| -> Result<String, m::CommitBuildError> {
        let words: Vec<&str> = argv.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["git", "fetch", "--quiet", _] => Ok(String::new()),
            ["git", "rev-parse", "--verify", "--end-of-options", _] => Ok(commit.clone()),
            ["git", "ls-remote", _, _, _] => Ok(format!("{commit}\trefs/heads/main\n")),
            ["git", "for-each-ref", _, _, _, _] => Ok(format!("{commit}\n")),
            _ => Err(m::CommitBuildError::Command(format!("unexpected: {argv:?}"))),
        }
    };
    assert_eq!(m::resolve_revision("main", "origin", &run).unwrap(), commit);
    let never = |_: &[String]| -> Result<String, m::CommitBuildError> {
        panic!("bad revision must not run")
    };
    for bad in ["", "--all", "-x"] {
        assert_eq!(
            m::resolve_revision(bad, "origin", &never),
            Err(m::CommitBuildError::BadRevision),
            "{bad:?}"
        );
    }
}

/// In-memory git/gh double behind `publish_receipt`, mirroring
/// `test_post_build_receipts_bind_kind_commit_and_run_without_same_second_collisions`.
struct ReceiptWorld {
    commit: String,
    tags: RefCell<HashMap<String, String>>,
}

impl ReceiptWorld {
    fn run(&self) -> impl Fn(&[String]) -> Result<String, m::CommitBuildError> + '_ {
        move |argv: &[String]| {
            let words: Vec<&str> = argv.iter().map(String::as_str).collect();
            match words.as_slice() {
                ["gh", "api", url, "--jq", ".permission"] if url.contains("/permission") => {
                    Ok("write".to_string())
                }
                ["gh", "api", url] if url.contains("/actions/runs/") => {
                    let run_id = url.rsplit('/').next().unwrap_or("");
                    Ok(json!({
                        "id": run_id.parse::<u64>().unwrap_or(0),
                        "event": "workflow_dispatch",
                        "status": "in_progress",
                        "head_branch": "main",
                        "head_sha": self.commit,
                        "created_at": "2026-09-22T01:23:45Z",
                    })
                    .to_string())
                }
                ["git", "ls-remote", "origin", first, second] => {
                    if *first == "refs/heads/*" {
                        Ok(format!("{}\trefs/heads/main\n", self.commit))
                    } else if let Some(tag) = first.strip_prefix("refs/tags/") {
                        if self.tags.borrow().contains_key(tag) {
                            Ok(format!("obj-{tag}\t{first}\n{}\t{second}\n", self.commit))
                        } else {
                            Ok(String::new())
                        }
                    } else {
                        Ok(String::new())
                    }
                }
                ["git", "ls-remote", ..] => Ok(String::new()),
                ["git", "for-each-ref", ..] => Ok(format!("{}\n", self.commit)),
                ["git", "rev-parse", "--verify", gitref] => {
                    let tag = gitref.strip_prefix("refs/tags/").unwrap_or("");
                    if self.tags.borrow().contains_key(tag) {
                        Ok(format!("obj-{tag}"))
                    } else {
                        Err(m::CommitBuildError::Command("no such tag".to_string()))
                    }
                }
                ["git", "rev-parse", target] => {
                    if target.ends_with("^{commit}") {
                        Ok(self.commit.clone())
                    } else if target.starts_with("refs/tags/") {
                        Ok("obj-tag".to_string())
                    } else {
                        Err(m::CommitBuildError::Command("no such ref".to_string()))
                    }
                }
                ["git", "cat-file", "-t", _] => Ok("tag".to_string()),
                ["git", "tag", "-l", tag, "--format=%(contents)"] => self
                    .tags
                    .borrow()
                    .get(*tag)
                    .cloned()
                    .ok_or_else(|| m::CommitBuildError::Command("no such tag".to_string())),
                ["git", "fetch", ..] => Ok(String::new()),
                ["git", "-c", _, "-c", _, "tag", "-a", tag, commit, "-m", message] => {
                    assert_eq!(*commit, self.commit);
                    self.tags
                        .borrow_mut()
                        .insert(tag.to_string(), message.to_string());
                    Ok(String::new())
                }
                ["git", "push", ..] => Ok(String::new()),
                _ => Err(m::CommitBuildError::Command(format!("unexpected: {argv:?}"))),
            }
        }
    }
}

fn receipt_env(commit: &str, run_id: &str) -> HashMap<String, String> {
    let mut env = trust_env(commit);
    env.insert("GITHUB_ACTIONS".to_string(), "true".to_string());
    env.insert("GITHUB_RUN_ID".to_string(), run_id.to_string());
    env
}

#[test]
fn publish_receipt_creates_verifies_and_replays() {
    let commit = sha('a');
    let world = ReceiptWorld {
        commit: commit.clone(),
        tags: RefCell::new(HashMap::new()),
    };
    let run = world.run();
    let base = receipt_env(&commit, "123");
    let first = m::publish_receipt("commit", &base, "0.0.0", &commit, &json!({"bundleEnv": {}}), &run)
        .unwrap();
    assert_eq!(first["tag"], json!("v0.0.0+commit.20260922T012345Z.123"));
    let second = m::publish_receipt(
        "commit",
        &receipt_env(&commit, "124"),
        "0.0.0",
        &commit,
        &json!({"bundleEnv": {}}),
        &run,
    )
    .unwrap();
    assert_eq!(second["tag"], json!("v0.0.0+commit.20260922T012345Z.124"));
    assert_ne!(first["tag"], second["tag"]);
    // Exact replay verifies and returns the same record.
    let replay = m::publish_receipt("commit", &base, "0.0.0", &commit, &json!({"bundleEnv": {}}), &run)
        .unwrap();
    assert_eq!(replay, first);
    // The stored message decodes back to the record (armor-split reader).
    let stored = world
        .tags
        .borrow()
        .get("v0.0.0+commit.20260922T012345Z.123")
        .cloned()
        .unwrap();
    assert_eq!(m::tag_record(&stored).unwrap(), first);
}

#[test]
fn publish_receipt_refuses_a_foreign_run() {
    let commit = sha('a');
    let world = ReceiptWorld {
        commit: commit.clone(),
        tags: RefCell::new(HashMap::new()),
    };
    let run = world.run();
    let mut env = receipt_env(&commit, "123");
    env.insert("GITHUB_SHA".to_string(), sha('b'));
    assert_eq!(
        m::publish_receipt("commit", &env, "0.0.0", &commit, &json!({}), &run),
        Err(m::CommitBuildError::RunMismatch)
    );
    let env = trust_env(&commit);
    assert_eq!(
        m::publish_receipt("commit", &env, "0.0.0", &commit, &json!({}), &run),
        Err(m::CommitBuildError::NoRunId)
    );
}
