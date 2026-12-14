//! Parity oracles for `scripts/termux/deb_version.py` @ a6d60ed.
//! Mirrors `tests/scripts/test_termux_deb_version.py`: literal tag boundaries,
//! the stable/canary shape table, malformed-tag rejection by every mapping,
//! CLI dispatch codes, and the `build_deb.sh` release-version stamp.

use hermes_tools::termux_deb_version::{
    channel_for_tag, deb_version_for_tag, parse_tag, release_version_for_tag, run_cli,
    MalformedTag, ParsedTag, USAGE,
};

fn assert_std_error<E: std::error::Error>(_: &E) {}

#[test]
fn tag_mapping_matches_upstream_table() {
    // test_tag_mapping rows: (tag, deb version, channel).
    let rows = [
        ("v1.2.3", "1.2.3-1", "stable"),
        ("v26.8.31", "26.8.31-1", "stable"),
        ("v126.8.31", "126.8.31-1", "stable"),
        ("v1.234.567", "1.234.567-1", "stable"),
        (
            "canary.20260831T120000Z-v0.20.6",
            "0.20.6~canary.20260831T120000Z-1",
            "canary",
        ),
        (
            "commit.20260831T120000Z-v0.20.6",
            "0.20.6~commit.20260831T120000Z-1",
            "commit",
        ),
    ];
    for (tag, version, channel) in rows {
        assert_eq!(
            deb_version_for_tag(tag).ok().as_deref(),
            Some(version),
            "tag {tag}"
        );
        assert_eq!(channel_for_tag(tag), Ok(channel), "tag {tag}");
    }
}

#[test]
fn release_version_matches_build_deb_stamp() {
    // test_build_deb_stamps_the_tags_release_version: the install stamp's
    // base/display version, never the tag with its first character cut off.
    assert_eq!(
        release_version_for_tag("v1.2.3").ok().as_deref(),
        Some("1.2.3")
    );
    assert_eq!(
        release_version_for_tag("canary.20261021T064100Z-v1.2.3")
            .ok()
            .as_deref(),
        Some("1.2.3+canary.20261021T064100Z")
    );
    assert_eq!(
        release_version_for_tag("commit.20260831T120000Z-v0.20.6")
            .ok()
            .as_deref(),
        Some("0.20.6+commit.20260831T120000Z")
    );
}

#[test]
fn canary_shape_tracks_stable_shape_per_component() {
    // A canary cut over an accepted stable tag is accepted with the same
    // numeric components (mirrors the semver-handoff boundary test).
    let stable = parse_tag("v1.9.15").expect("stable tag parses");
    let canary = parse_tag("canary.20260916T120000Z-v1.9.15")
        .expect("canary over newest stable parses");
    assert_eq!(
        (canary.major, canary.minor, canary.patch),
        (stable.major, stable.minor, stable.patch)
    );
    assert_eq!(canary.kind.as_deref(), Some("canary"));
    assert_eq!(
        deb_version_for_tag("canary.20260916T120000Z-v1.9.15")
            .ok()
            .as_deref(),
        Some("1.9.15~canary.20260916T120000Z-1")
    );
}

#[test]
fn malformed_tags_rejected_by_every_mapping() {
    // test_malformed_tags_rejected_by_both_mappings, extended to all three
    // mappings (same shared regex, so rejection is identical).
    let bad = [
        "",
        "1.2.3",
        "v1.2",
        "v1.2.3.4",
        "v1.2.3-",
        "v1.2.3-canary",
        "v1.2.3-canary.abc",
        "v1.2.3-beta.1",
        "v1.2.x",
        "v-1.2.3",
        "v2026.9.15",
        "v1.2.3-canary.202608311",
        "v1.2.3-canary.12345678",
        "v1.2.3-canary.202608311200001",
        "v1.2.3+canary.20261021T064100Z",
    ];
    for tag in bad {
        assert!(deb_version_for_tag(tag).is_err(), "deb rejects {tag:?}");
        assert!(channel_for_tag(tag).is_err(), "channel rejects {tag:?}");
        assert!(release_version_for_tag(tag).is_err(), "release rejects {tag:?}");
    }
}

#[test]
fn malformed_error_names_tag_and_expected_shapes() {
    let err = deb_version_for_tag("v1.2").expect_err("v1.2 is malformed");
    assert_eq!(
        err.to_string(),
        "malformed release tag 'v1.2': expected v<MAJOR>.<MINOR>.<PATCH> or canary|commit.<UTC timestamp>-v<MAJOR>.<MINOR>.<PATCH>"
    );
    assert_eq!(err.tag, "v1.2");
    assert_std_error(&err);
    // Same rejection surface through the error value itself.
    let err: MalformedTag = channel_for_tag("nope").expect_err("rejected");
    assert!(err.to_string().contains("malformed release tag"));
    assert!(err.to_string().contains("'nope'"));
}

#[test]
fn parse_tag_splits_shared_regex_groups() {
    assert_eq!(
        parse_tag("v1.2.3"),
        Ok(ParsedTag {
            kind: None,
            ts: None,
            major: "1".to_string(),
            minor: "2".to_string(),
            patch: "3".to_string(),
        })
    );
    assert_eq!(
        parse_tag("commit.20260831T120000Z-v0.20.6"),
        Ok(ParsedTag {
            kind: Some("commit".to_string()),
            ts: Some("20260831T120000Z".to_string()),
            major: "0".to_string(),
            minor: "20".to_string(),
            patch: "6".to_string(),
        })
    );
}

#[test]
fn cli_dispatch_matches_upstream_status_and_output() {
    // test_cli_dispatch rows: (args, status, stdout-trimmed).
    let rows: &[(&[&str], i32, &str)] = &[
        (&["v9.8.7"], 0, "9.8.7-1"),
        (&["--channel", "v9.8.7"], 0, "stable"),
        (
            &["--channel", "canary.20260831T120000Z-v9.8.7"],
            0,
            "canary",
        ),
        (
            &["--channel", "commit.20260831T120000Z-v9.8.7"],
            0,
            "commit",
        ),
        (
            &["commit.20260831T120000Z-v9.8.7"],
            0,
            "9.8.7~commit.20260831T120000Z-1",
        ),
        (
            &["--release-version", "canary.20261021T064100Z-v1.2.3"],
            0,
            "1.2.3+canary.20261021T064100Z",
        ),
        (&["v1.2"], 1, ""),
        (&["--channel", "v1.2"], 1, ""),
    ];
    for &(args, status, output) in rows {
        let out = run_cli(args);
        assert_eq!(out.exit_code, status, "args {args:?}");
        assert_eq!(out.stdout.trim(), output, "args {args:?}");
        if status == 0 {
            assert!(out.stderr.is_empty(), "args {args:?}");
        } else {
            assert!(!out.stderr.is_empty(), "args {args:?}");
        }
    }
}

#[test]
fn cli_usage_error_reports_exact_line() {
    for args in [&[][..], &["a", "b"][..], &["--channel"][..]] {
        let out = run_cli(args);
        assert_eq!(out.exit_code, 2, "args {args:?}");
        assert!(out.stdout.is_empty());
        assert_eq!(out.stderr, format!("{USAGE}\n"));
    }
    // Malformed tag keeps the upstream `deb_version: ...` stderr prefix.
    let out = run_cli(&["v1.2.3+canary.20261021T064100Z"]);
    assert_eq!(out.exit_code, 1);
    assert!(out.stdout.is_empty());
    assert!(out.stderr.starts_with("deb_version: malformed release tag"));
}

#[test]
fn tilde_ranks_canary_below_stable_without_dpkg() {
    // Upstream proves this with native dpkg; the static property the port
    // owns is the shape that makes it true: the pre-release separator is
    // `~` (sorts before end-of-string in dpkg order) and stable has none.
    let canary = deb_version_for_tag("canary.20260831T120000Z-v1.2.3").expect("canary");
    let stable = deb_version_for_tag("v1.2.3").expect("stable");
    assert!(canary.contains('~'), "canary carries ~: {canary}");
    assert!(!stable.contains('~'), "stable carries no ~: {stable}");
    assert!(canary.ends_with("-1") && stable.ends_with("-1"));
}
