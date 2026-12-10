//! Parity tests for `scripts/releases/docker.py` @ a6d60ed.
//!
//! Upstream contracts covered: stable/canary tag admission (including the
//! dead `vX.Y.Z-rc` suffix and CalVer refusals), attempt-ref manifests,
//! manifest verify mismatches, archive-hash manifests backed by real file
//! bytes, promotion reusing the receipt digest, independent desktop
//! digests, desktop-gated promotion, alias retry/read-back behavior, the
//! canary rollback guard, and the desktop-aware `published_digest`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use hermes_tools::releases_docker::{
    build_manifest, canary_timestamp, is_canary_image_tag, live_stamp_from_published_version,
    output, parse_manifest, promote_canary, promote_stable, published_canary_timestamp,
    published_digest, refuse_canary_rollback, require_release_image_tag, require_stable_tag,
    sha256_file, stable_alias_digest, stable_desktop_alias_behind, verify_manifest,
    DockerReleaseError, ARCHES, IMAGE, MANIFEST_SCHEMA,
};

fn digests(a: &str, b: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("amd64".to_owned(), a.to_owned()),
        ("arm64".to_owned(), b.to_owned()),
    ])
}

fn hex(c: char, n: usize) -> String {
    std::iter::repeat(c).take(n).collect()
}

fn run_err(msg: &str) -> DockerReleaseError {
    DockerReleaseError(format!("command failed: {msg}"))
}

#[test]
fn stable_tag_policy_rejects_legacy_shapes() {
    for tag in ["v2026.9.21", "v1000.0.0", "v1.01.0", "v1.0.0-canary.20260921000000"] {
        assert!(
            require_stable_tag(tag).is_err(),
            "must refuse CalVer/legacy tag {tag}"
        );
    }
    assert_eq!(require_stable_tag("v1.0.0").unwrap(), "v1.0.0");
    assert_eq!(require_stable_tag("v999.0.0").unwrap(), "v999.0.0");
    assert_eq!(
        require_stable_tag("rc.1-v1.2.3").unwrap(),
        "rc.1-v1.2.3"
    );
}

#[test]
fn canary_tags_have_their_own_aliases_and_never_stable_ones() {
    let tag = "canary.20261028T064100Z-v1.2.3";
    assert!(is_canary_image_tag(tag));
    assert!(!is_canary_image_tag("v1.2.3-canary.20261021T064100Z"));
    assert!(!is_canary_image_tag("v1.2.3"));
    assert_eq!(require_release_image_tag(tag).unwrap(), tag);
    assert!(require_stable_tag(tag).is_err());
    assert!(require_release_image_tag("not-a-tag").is_err());
    assert_eq!(
        build_manifest(tag, &hex('a', 40), &digests(&hex('1', 64), &hex('2', 64)), None)
            .unwrap()["tag"],
        serde_json::Value::String(tag.to_owned())
    );
    let run = |_: &[String]| -> Result<String, DockerReleaseError> { Ok(String::new()) };
    let sleep = |_: u64| {};
    assert!(promote_stable(tag, &format!("sha256:{}", hex('1', 64)), "v1.2.3", &run, &sleep).is_err());
    assert!(promote_canary("rc.2-v1.2.3", None, &run, &sleep).is_err());
    assert_eq!(canary_timestamp(tag).unwrap(), "20261028T064100Z");
    assert_eq!(
        published_canary_timestamp("v1.2.3+canary.20261028T064100Z").unwrap(),
        "20261028T064100Z"
    );
}

#[test]
fn manifest_roundtrip_and_archive_hashes_use_real_file_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("amd64.tar");
    let second = dir.path().join("arm64.tar");
    std::fs::write(&first, b"first archive").unwrap();
    std::fs::write(&second, b"second archive").unwrap();
    let expected = digests(&sha256_file(&first).unwrap(), &sha256_file(&second).unwrap());

    let plain = build_manifest("v1.2.3", &hex('a', 40), &digests(&hex('b', 64), &hex('c', 64)), None).unwrap();
    assert_eq!(plain["schema"].as_u64(), Some(MANIFEST_SCHEMA));
    assert_eq!(
        plain["digests"]["amd64"],
        serde_json::Value::String(hex('b', 64))
    );
    assert!(plain.get("archives").is_none());

    let hashed = build_manifest("v1.2.3", &hex('a', 40), &digests(&hex('b', 64), &hex('c', 64)), Some(&expected)).unwrap();
    assert_eq!(
        hashed["archives"]["amd64"],
        serde_json::Value::String(expected["amd64"].clone())
    );
    assert_eq!(
        hashed["archives"]["arm64"],
        serde_json::Value::String(expected["arm64"].clone())
    );

    let round = parse_manifest(serde_json::to_vec(&hashed).unwrap().as_slice()).unwrap();
    assert_eq!(round["tag"], serde_json::Value::String("v1.2.3".to_owned()));
    verify_manifest(&round, "v1.2.3", &hex('a', 40)).unwrap();
    assert!(verify_manifest(&round, "v1.2.4", &hex('a', 40)).is_err());
    assert!(verify_manifest(&round, "v1.2.3", &hex('b', 40)).is_err());

    // Dead suffix shape is refused both when building and when parsing.
    assert!(build_manifest("v1.2.3-rc", &hex('a', 40), &digests(&hex('b', 64), &hex('c', 64)), None).is_err());
    let mut bad_tag = hashed.clone();
    bad_tag["tag"] = serde_json::Value::String("not-a-tag".to_owned());
    assert!(parse_manifest(serde_json::to_vec(&bad_tag).unwrap().as_slice()).is_err());
}

#[test]
fn manifest_rejects_every_malformed_identity() {
    let good = build_manifest("v1.2.3", &hex('a', 40), &digests(&hex('b', 64), &hex('c', 64)), None).unwrap();
    // Non-JSON.
    assert!(parse_manifest(b"not json").is_err());
    // Schema mismatch.
    let mut schema = good.clone();
    schema["schema"] = serde_json::Value::Number(2.into());
    assert!(parse_manifest(serde_json::to_vec(&schema).unwrap().as_slice()).is_err());
    // Missing arch.
    let mut missing = good.clone();
    missing["digests"] = serde_json::json!({"amd64": hex('b', 64)});
    assert!(parse_manifest(serde_json::to_vec(&missing).unwrap().as_slice()).is_err());
    // Bad hex.
    let mut badhex = good.clone();
    badhex["digests"] = serde_json::json!({"amd64": hex('b', 64), "arm64": hex('z', 64)});
    assert!(parse_manifest(serde_json::to_vec(&badhex).unwrap().as_slice()).is_err());
    // Bad commit.
    let mut badcommit = good.clone();
    badcommit["commit"] = serde_json::Value::String(hex('z', 40));
    assert!(parse_manifest(serde_json::to_vec(&badcommit).unwrap().as_slice()).is_err());
    // Archives must cover both arches.
    let mut badarch = good.clone();
    badarch["archives"] = serde_json::json!({"amd64": hex('d', 64)});
    assert!(parse_manifest(serde_json::to_vec(&badarch).unwrap().as_slice()).is_err());
    // Invalid published manifest-list digest.
    let mut badlist = good.clone();
    badlist["list-digest"] = serde_json::Value::String("sha256:wrong".to_owned());
    assert!(parse_manifest(serde_json::to_vec(&badlist).unwrap().as_slice()).is_err());
    // A valid published list digest parses.
    let mut with_list = good.clone();
    with_list["list-digest"] = serde_json::Value::String(format!("sha256:{}", hex('d', 64)));
    assert!(parse_manifest(serde_json::to_vec(&with_list).unwrap().as_slice()).is_ok());
    // Attempt-ref manifests parse.
    let attempt = build_manifest("rc.1-v1.2.3", &hex('a', 40), &digests(&hex('b', 64), &hex('c', 64)), None).unwrap();
    assert_eq!(
        parse_manifest(serde_json::to_vec(&attempt).unwrap().as_slice()).unwrap()["tag"],
        serde_json::Value::String("rc.1-v1.2.3".to_owned())
    );
}

#[test]
fn promotion_reuses_the_receipt_digest_without_rebuilding() {
    let digest = format!("sha256:{}", hex('d', 64));
    let calls: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let run = {
        let calls = Arc::clone(&calls);
        let digest = digest.clone();
        move |argv: &[String]| -> Result<String, DockerReleaseError> {
            calls.lock().unwrap().push(argv.to_vec());
            if argv[1..4] == ["buildx", "imagetools", "inspect"] {
                return Ok(digest.clone());
            }
            if argv[1..4] == ["buildx", "imagetools", "create"] {
                return Ok(String::new());
            }
            panic!("unexpected argv {argv:?}");
        }
    };
    promote_stable("rc.1-v1.2.3", &digest, "v1.2.3", &run, &|_| {}).unwrap();
    let calls = calls.lock().unwrap();
    let create = calls.iter().find(|argv| argv[3] == "create").unwrap();
    assert_eq!(create.last().unwrap(), &format!("{IMAGE}@{digest}"));
    assert!(calls.iter().all(|argv| !argv.contains(&"build".to_owned())));

    let wrong = format!("sha256:{}", hex('e', 64));
    assert!(
        promote_stable("rc.1-v1.2.3", &digest, "v1.2.3", &|_: &[String]| Ok(wrong.clone()), &|_| {})
            .unwrap_err()
            .to_string()
            .contains("versioned tag")
    );
}

#[test]
fn promotion_preserves_independent_desktop_digest() {
    let slim = format!("sha256:{}", hex('d', 64));
    let desktop = format!("sha256:{}", hex('e', 64));
    let inspected: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let created: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let run = {
        let inspected = Arc::clone(&inspected);
        let created = Arc::clone(&created);
        let (slim, desktop) = (slim.clone(), desktop.clone());
        move |argv: &[String]| -> Result<String, DockerReleaseError> {
            if argv[3] == "inspect" {
                inspected.lock().unwrap().push(argv[4].clone());
                if argv[4].ends_with("-desktop") {
                    return Ok(desktop.clone());
                }
                return Ok(slim.clone());
            }
            if argv[3] == "create" {
                created.lock().unwrap().push(argv.to_vec());
                return Ok(String::new());
            }
            panic!("unexpected argv {argv:?}");
        }
    };
    promote_stable("rc.1-v1.2.3", &slim, "v1.2.3", &run, &|_| {}).unwrap();
    let inspected = inspected.lock().unwrap();
    assert!(inspected.contains(&format!("{IMAGE}:rc.1-v1.2.3-desktop")));
    assert!(inspected.contains(&format!("{IMAGE}:stable-desktop")));
    assert!(inspected.contains(&format!("{IMAGE}:latest-desktop")));
    let created = created.lock().unwrap();
    let mut sets: Vec<Vec<String>> = created.iter().map(|cmd| cmd[4..].to_vec()).collect();
    sets.sort();
    let mut want = vec![
        vec![
            "-t".to_owned(),
            format!("{IMAGE}:v1.2.3"),
            "-t".to_owned(),
            format!("{IMAGE}:stable"),
            "-t".to_owned(),
            format!("{IMAGE}:latest"),
            format!("{IMAGE}@{slim}"),
        ],
        vec![
            "-t".to_owned(),
            format!("{IMAGE}:v1.2.3-desktop"),
            "-t".to_owned(),
            format!("{IMAGE}:stable-desktop"),
            "-t".to_owned(),
            format!("{IMAGE}:latest-desktop"),
            format!("{IMAGE}@{desktop}"),
        ],
    ];
    want.sort();
    assert_eq!(sets, want);
}

#[test]
fn promotion_requires_desktop_version_before_moving_any_alias() {
    let created: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let run = {
        let created = Arc::clone(&created);
        move |argv: &[String]| -> Result<String, DockerReleaseError> {
            if argv[3] == "inspect" {
                if argv[4].ends_with("-desktop") {
                    return Err(run_err("missing desktop"));
                }
                return Ok(format!("sha256:{}", hex('d', 64)));
            }
            created.lock().unwrap().push(argv.to_vec());
            Ok(String::new())
        }
    };
    let err = promote_stable(
        "rc.1-v1.2.3",
        &format!("sha256:{}", hex('d', 64)),
        "v1.2.3",
        &run,
        &|_| {},
    )
    .unwrap_err();
    assert!(err.to_string().contains("desktop"), "{err}");
    assert!(created.lock().unwrap().is_empty());
}

#[test]
fn published_digest_checks_desktop_tag() {
    let inspected: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let run = {
        let inspected = Arc::clone(&inspected);
        move |argv: &[String]| -> Result<String, DockerReleaseError> {
            inspected.lock().unwrap().push(argv[4].clone());
            if argv[4].ends_with("-desktop") {
                return Ok(format!("sha256:{}", hex('e', 64)));
            }
            Ok(format!("sha256:{}", hex('d', 64)))
        }
    };
    assert_eq!(
        published_digest("v1.2.3", &run).unwrap(),
        format!("sha256:{}", hex('d', 64))
    );
    assert_eq!(
        *inspected.lock().unwrap(),
        vec![
            format!("{IMAGE}:v1.2.3"),
            format!("{IMAGE}:v1.2.3-desktop"),
        ]
    );
    let bad = |argv: &[String]| -> Result<String, DockerReleaseError> {
        if argv[4].ends_with("-desktop") {
            return Ok("garbage".to_owned());
        }
        Ok(format!("sha256:{}", hex('d', 64)))
    };
    assert!(
        published_digest("v1.2.3", &bad)
            .unwrap_err()
            .to_string()
            .contains("desktop")
    );
}

#[test]
fn alias_publication_retries_push_and_each_alias_readback() {
    use std::collections::HashMap;
    let digest = format!("sha256:{}", hex('d', 64));
    let creates: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let inspections: Arc<Mutex<HashMap<String, usize>>> = Arc::new(Mutex::new(HashMap::new()));
    let sleeps: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
    let run = {
        let (creates, inspections) = (Arc::clone(&creates), Arc::clone(&inspections));
        let digest = digest.clone();
        move |argv: &[String]| -> Result<String, DockerReleaseError> {
            if argv[3] == "create" {
                creates.lock().unwrap().push(argv.to_vec());
                if creates.lock().unwrap().len() == 1 {
                    return Err(run_err("push failed"));
                }
                return Ok(String::new());
            }
            assert_eq!(argv[3], "inspect");
            let mut map = inspections.lock().unwrap();
            let n = map.entry(argv[4].clone()).or_insert(0);
            *n += 1;
            if *n == 2 {
                Ok(digest.clone())
            } else {
                Ok(format!("sha256:{}", hex('e', 64)))
            }
        }
    };
    let sleep = {
        let sleeps = Arc::clone(&sleeps);
        move |s: u64| sleeps.lock().unwrap().push(s)
    };
    // Exercise the retry path through a full stable promotion.
    promote_stable("rc.1-v1.2.3", &digest, "v1.2.3", &run, &sleep).unwrap();
    assert_eq!(*sleeps.lock().unwrap(), vec![20, 20, 20, 20, 20, 20, 20]);
    let creates = creates.lock().unwrap();
    assert_eq!(creates.len(), 4);
    for cmd in creates.iter() {
        assert_eq!(&cmd[1..4], &["buildx", "imagetools", "create"]);
    }
}

#[test]
fn both_policies_preserve_retry_exhaustion_and_fail_closed() {
    for policy in ["stable", "canary"] {
        for failure in ["push", "readback", "inspect"] {
            let tag = if policy == "stable" {
                "rc.1-v1.2.3"
            } else {
                "canary.20261028T120000Z-v1.2.3"
            };
            let digest = format!("sha256:{}", hex('d', 64));
            let calls: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
            let sleeps: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
            let run = {
                let calls = Arc::clone(&calls);
                let digest = digest.clone();
                move |argv: &[String]| -> Result<String, DockerReleaseError> {
                    calls.lock().unwrap().push(argv.to_vec());
                    if argv[3] == "create" {
                        if failure == "push" {
                            return Err(run_err("push failed"));
                        }
                        return Ok(String::new());
                    }
                    if argv[4] == format!("{IMAGE}:{tag}")
                        || argv[4] == format!("{IMAGE}:{tag}-desktop")
                    {
                        return Ok(digest.clone());
                    }
                    if failure == "inspect" {
                        return Err(run_err("inspect failed"));
                    }
                    Ok(format!("sha256:{}", hex('e', 64)))
                }
            };
            let sleep = {
                let sleeps = Arc::clone(&sleeps);
                move |s: u64| sleeps.lock().unwrap().push(s)
            };
            let result = if policy == "stable" {
                promote_stable(tag, &digest, "v1.2.3", &run, &sleep)
            } else {
                promote_canary(tag, None, &run, &sleep)
            };
            assert!(result.is_err(), "policy {policy} failure {failure} must fail");
            let calls = calls.lock().unwrap();
            assert_eq!(calls[0][4], format!("{IMAGE}:{tag}"));
            assert_eq!(calls[1][4], format!("{IMAGE}:{tag}-desktop"));
            let creates = calls.iter().filter(|cmd| cmd[3] == "create").count();
            assert_eq!(creates, if failure == "push" { 3 } else { 1 });
            if failure == "inspect" {
                assert!(sleeps.lock().unwrap().is_empty());
            } else {
                assert_eq!(*sleeps.lock().unwrap(), vec![20, 20]);
            }
            if failure == "readback" {
                assert!(result.unwrap_err().to_string().contains("read-back mismatch"));
                assert_eq!(calls.iter().filter(|cmd| cmd[3] == "inspect").count(), 5);
            }
            if policy == "canary" {
                for cmd in calls.iter().filter(|cmd| cmd[3] == "create") {
                    assert_eq!(
                        cmd[4..],
                        [
                            "-t".to_owned(),
                            format!("{IMAGE}:canary"),
                            format!("{IMAGE}@{digest}"),
                        ]
                    );
                }
            }
        }
    }
}

#[test]
fn promote_canary_refuses_rollback_behind_live_head() {
    let older = "canary.20261027T064100Z-v1.2.3";
    let calls: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let run = {
        let calls = Arc::clone(&calls);
        move |argv: &[String]| -> Result<String, DockerReleaseError> {
            calls.lock().unwrap().push(argv.to_vec());
            panic!("docker must not run for a stale canary");
        }
    };
    let err = promote_canary(
        older,
        Some("20261028T064100Z"),
        &run,
        &|_| {},
    )
    .unwrap_err();
    assert!(err.to_string().contains("roll Docker canary aliases back"), "{err}");
    assert!(calls.lock().unwrap().is_empty());

    // Same-stamp retry and a newer canary over a legacy head are allowed.
    for (candidate, live) in [
        ("canary.20261028T064100Z-v1.2.3", "20261028T064100Z"),
        ("canary.20261120T064100Z-v0.23.2", "20261119T064637Z"),
    ] {
        let seen: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
        let digest = format!("sha256:{}", hex('d', 64));
        let run = {
            let seen = Arc::clone(&seen);
            move |argv: &[String]| -> Result<String, DockerReleaseError> {
                seen.lock().unwrap().push(argv.to_vec());
                if argv[3] == "create" {
                    return Ok(String::new());
                }
                Ok(digest.clone())
            }
        };
        promote_canary(candidate, Some(live), &run, &|_| {}).unwrap();
        assert_eq!(
            seen.lock().unwrap().iter().filter(|cmd| cmd[3] == "create").count(),
            2
        );
    }

    // Guard unit: newer-or-equal passes, older fails.
    refuse_canary_rollback(Some("20261028T064100Z"), "canary.20261028T064100Z-v1.2.3").unwrap();
    assert!(refuse_canary_rollback(Some("20261028T064100Z"), older).is_err());

    // Live-head derivation: none before publication, stamp after, error on garbage.
    assert_eq!(live_stamp_from_published_version(None).unwrap(), None);
    assert_eq!(
        live_stamp_from_published_version(Some(("1.2.3+canary.20261028T064100Z", &hex('b', 40)))).unwrap(),
        Some("20261028T064100Z".to_owned())
    );
    assert!(live_stamp_from_published_version(Some(("1.2.3", &hex('b', 40)))).is_err());
}

#[test]
fn stable_alias_helpers_read_both_attempt_images() {
    // Missing alias reads as None.
    assert_eq!(
        stable_alias_digest(&|_: &[String]| Err(run_err("missing"))).unwrap(),
        None
    );
    // Invalid digest fails closed.
    assert!(
        stable_alias_digest(&|_: &[String]| Ok("garbage".to_owned())).is_err()
    );
    // Valid digest returns.
    let digest = format!("sha256:{}", hex('d', 64));
    assert_eq!(
        stable_alias_digest(&|_: &[String]| Ok(digest.clone())).unwrap(),
        Some(digest)
    );

    // Behind when the alias misses the attempt image.
    let behind = |alias: String, attempt: String| {
        move |argv: &[String]| -> Result<String, DockerReleaseError> {
            if argv[4] == format!("{IMAGE}:stable-desktop") {
                return Ok(alias.clone());
            }
            Ok(attempt.clone())
        }
    };
    assert!(
        stable_desktop_alias_behind(
            "v1.2.3",
            &behind(format!("sha256:{}", hex('e', 64)), format!("sha256:{}", hex('d', 64)))
        )
        .unwrap()
    );
    assert!(
        !stable_desktop_alias_behind(
            "v1.2.3",
            &behind(format!("sha256:{}", hex('d', 64)), format!("sha256:{}", hex('d', 64)))
        )
        .unwrap()
    );
    // Unreadable alias or attempt proves nothing either way.
    assert!(
        !stable_desktop_alias_behind("v1.2.3", &|_: &[String]| Err(run_err("missing"))).unwrap()
    );
    assert!(stable_desktop_alias_behind("not-a-tag", &|_: &[String]| Ok("x".to_owned())).is_err());
}

#[test]
fn output_strips_whitespace_and_quotes_like_subprocess_wrapper() {
    assert_eq!(output(&["echo".to_owned(), "hello".to_owned()]).unwrap(), "hello");
    assert_eq!(output(&["echo".to_owned(), "\"hi\"".to_owned()]).unwrap(), "hi");
    assert!(output(&[]).is_err());
}

#[test]
fn arches_and_schema_match_upstream_contract() {
    assert_eq!(ARCHES, ["amd64", "arm64"]);
    assert_eq!(MANIFEST_SCHEMA, 1);
    assert_eq!(IMAGE, "nousresearch/hermes-agent");
}
