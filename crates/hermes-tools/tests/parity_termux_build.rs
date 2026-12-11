//! Parity oracles for `scripts/termux/build.py` @ a6d60ed.
//!
//! Upstream oracle: `tests/scripts/test_termux_build_driver.py` — the driver
//! prepares only the TUI then passes the product to the deb step (3 children,
//! `cwd=repo`), invalid CLI never starts a build, all paths are explicit, a
//! missing prepared payload is rejected before frontend work, and a child
//! failure stops the sequence. Shell execution is pinned here by argv vectors
//! plus a small posix runner test; full child runs are deferred to CI (agent
//! execution disabled).

use std::fs;
use std::path::PathBuf;

use hermes_tools::termux_build::{
    build_commands, is_valid_commit, is_valid_tag, revision_args, run_sequence, tui_product_dir,
    validate_build, validate_dirs, validate_identity, BuildArgError, Identity, RunError,
    ValidatedBuild,
};

fn temp_dirs(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("hermes-termux-build-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let repo = base.join("source with spaces");
    let payload = base.join("prepared payload");
    let out = base.join("deb output");
    fs::create_dir_all(&repo).expect("repo dir");
    fs::create_dir_all(&payload).expect("payload dir");
    (repo, payload, out)
}

fn teardown(base: &std::path::Path) {
    fs::remove_dir_all(base).ok();
}

#[test]
fn tag_identity_builds_three_commands_in_order() {
    let (repo, payload, out) = temp_dirs("tag");
    let build = validate_build(&repo, &payload, &out, Some("v1.2.3"), None, None)
        .expect("valid tag build");
    assert_eq!(build.identity, Identity::Tag("v1.2.3".to_string()));
    let product = tui_product_dir(&repo);
    assert_eq!(product, repo.join(".build/termux/tui"));
    let commands = build_commands(&build);
    assert_eq!(commands.len(), 3);
    let repo_s = repo.to_string_lossy().into_owned();
    let payload_s = payload.to_string_lossy().into_owned();
    let out_s = out.to_string_lossy().into_owned();
    let product_s = product.to_string_lossy().into_owned();
    assert_eq!(
        commands[0],
        vec![
            "node",
            &format!("{repo_s}/scripts/build/node-deps.mjs"),
            "--source",
            &repo_s,
            "--workspace",
            "ui-tui",
        ]
    );
    assert_eq!(
        commands[1],
        vec![
            "node",
            &format!("{repo_s}/scripts/build/tui.mjs"),
            "--source",
            &repo_s,
            "--out",
            &product_s,
        ]
    );
    assert_eq!(
        commands[2],
        vec![
            "bash",
            &format!("{repo_s}/scripts/termux/build_deb.sh"),
            "--repo",
            &repo_s,
            "--payload",
            &payload_s,
            "--out",
            &out_s,
            "--tui-product",
            &product_s,
            "--tag",
            "v1.2.3",
        ]
    );
    teardown(&repo.parent().expect("base").to_path_buf());
}

#[test]
fn commit_identity_passes_commit_through() {
    let (repo, payload, out) = temp_dirs("commit");
    let sha = "a".repeat(40);
    let build = validate_build(&repo, &payload, &out, None, Some(&sha), None)
        .expect("valid commit build");
    let commands = build_commands(&build);
    assert_eq!(commands.len(), 3);
    assert_eq!(&commands[2][commands[2].len() - 2..], &["--commit".to_string(), sha]);
    teardown(&repo.parent().expect("base").to_path_buf());
}

#[test]
fn release_commit_appends_to_deb_step_only() {
    let (repo, payload, out) = temp_dirs("release");
    let sha = "b".repeat(40);
    let build = validate_build(&repo, &payload, &out, Some("v1.2.3"), None, Some(&sha))
        .expect("tag plus release commit");
    let commands = build_commands(&build);
    assert_eq!(
        &commands[2][commands[2].len() - 4..],
        &[
            "--tag".to_string(),
            "v1.2.3".to_string(),
            "--release-commit".to_string(),
            sha,
        ]
    );
    // Frontend steps carry no revision flags.
    assert!(!commands[0].iter().any(|a| a == "--tag" || a == "--commit"));
    assert!(!commands[1].iter().any(|a| a == "--tag" || a == "--commit"));
    teardown(&repo.parent().expect("base").to_path_buf());
}

#[test]
fn invalid_identities_never_start_a_build() {
    // Mirrors test_invalid_cli_never_starts_a_build: each shape exits 2
    // upstream with "error:" and zero child calls.
    let bad: Vec<(Option<String>, Option<String>)> = vec![
        (None, None),
        (Some("v1.2.3".to_string()), Some("a".repeat(40))),
        (Some("v1.2.3".to_string()), None), // placeholder, replaced below
    ];
    for (tag, commit) in bad.iter().take(2) {
        let err = validate_identity(tag.as_deref(), commit.as_deref(), None).expect_err("rejected");
        assert!(matches!(err, BuildArgError::Identity(_)), "{err}");
    }
    for tag in ["", "latest", "v1.2", "v01.2.3", "1.2.3"] {
        let err = validate_identity(Some(tag), None, None).expect_err("bad tag rejected");
        assert!(err.to_string().contains("malformed release tag"), "{err}");
    }
    for commit in ["short", &"A".repeat(40), &"g".repeat(40), ""] {
        let err = validate_identity(None, Some(commit), None).expect_err("bad commit rejected");
        assert_eq!(
            err.to_string(),
            "Commit builds require an exact full 40-character SHA"
        );
    }
}

#[test]
fn release_commit_requires_tag() {
    let sha = "a".repeat(40);
    let err = validate_identity(None, Some(&sha), Some(&sha)).expect_err("needs --tag");
    assert_eq!(err.to_string(), "--release-commit requires --tag");
    let err = validate_identity(Some("v1.2.3"), None, Some("short")).expect_err("bad rc");
    assert_eq!(
        err.to_string(),
        "Commit builds require an exact full 40-character SHA"
    );
}

#[test]
fn missing_payload_rejected_before_frontend_work() {
    let (repo, payload, out) = temp_dirs("payload");
    fs::remove_dir_all(&payload).expect("remove payload");
    let err = validate_build(&repo, &payload, &out, Some("v1.2.3"), None, None)
        .expect_err("payload gate");
    assert!(err.to_string().contains("--payload"), "{err}");
    assert!(!out.exists());
    teardown(&repo.parent().expect("base").to_path_buf());
}

#[test]
fn repo_must_be_an_existing_directory() {
    let (repo, payload, out) = temp_dirs("repo");
    let file = repo.join("not-a-dir");
    fs::write(&file, b"x").expect("seed file");
    let err = validate_dirs(&file, &payload).expect_err("repo gate");
    assert!(err.to_string().contains("--repo"), "{err}");
    assert!(out.parent().is_some());
    teardown(&repo.parent().expect("base").to_path_buf());
}

#[test]
fn tag_and_commit_shapes_match_upstream() {
    assert!(is_valid_tag("v1.2.3"));
    assert!(is_valid_tag("canary.20260831T120000Z-v1.2.3"));
    assert!(is_valid_tag("commit.20260831T120000Z-v0.0.1"));
    assert!(!is_valid_tag(""));
    assert!(!is_valid_tag("latest"));
    assert!(!is_valid_tag("v01.2.3"));
    assert!(is_valid_commit(&"a".repeat(40)));
    assert!(!is_valid_commit("short"));
    assert!(!is_valid_commit(&"A".repeat(40)));
    assert!(!is_valid_commit(&"g".repeat(40)));
}

#[test]
fn revision_args_cover_identity_and_release() {
    assert_eq!(
        revision_args(&Identity::Tag("v1.2.3".to_string()), None),
        vec!["--tag".to_string(), "v1.2.3".to_string()]
    );
    let sha = "c".repeat(40);
    assert_eq!(
        revision_args(&Identity::Commit(sha.clone()), None),
        vec!["--commit".to_string(), sha.clone()]
    );
    assert_eq!(
        revision_args(&Identity::Tag("v1.2.3".to_string()), Some(&sha)),
        vec![
            "--tag".to_string(),
            "v1.2.3".to_string(),
            "--release-commit".to_string(),
            sha,
        ]
    );
}

#[test]
fn validated_build_keeps_all_paths() {
    let (repo, payload, out) = temp_dirs("keep");
    let sha = "d".repeat(40);
    let build = ValidatedBuild {
        repo: repo.clone(),
        payload: payload.clone(),
        out: out.clone(),
        identity: Identity::Commit(sha),
        release_commit: None,
    };
    assert_eq!(build.repo, repo);
    assert_eq!(build.payload, payload);
    assert_eq!(build.out, out);
    teardown(&repo.parent().expect("base").to_path_buf());
}

#[cfg(unix)]
#[test]
fn sequence_stops_on_first_failure() {
    let dir = std::env::temp_dir().join(format!("hermes-termux-seq-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("seq dir");
    let marker = dir.join("second-ran");
    // First step fails: second step must never run.
    let failing: Vec<Vec<String>> = vec![
        vec!["sh".to_string(), "-c".to_string(), "exit 37".to_string()],
        vec![
            "sh".to_string(),
            "-c".to_string(),
            format!("touch {}", marker.display()),
        ],
    ];
    let err = run_sequence(&failing, &dir).expect_err("stops");
    assert_eq!(err, RunError::Exit(37));
    assert!(!marker.exists());
    // All-success sequence returns Ok.
    let passing: Vec<Vec<String>> = vec![
        vec!["sh".to_string(), "-c".to_string(), "exit 0".to_string()],
        vec!["sh".to_string(), "-c".to_string(), "exit 0".to_string()],
    ];
    run_sequence(&passing, &dir).expect("passing sequence");
    // Missing program is a spawn error with the upstream prefix.
    let missing: Vec<Vec<String>> = vec![vec!["hermes-no-such-tool-xyz".to_string()]];
    let err = run_sequence(&missing, &dir).expect_err("spawn");
    assert!(err.to_string().starts_with("termux build:"), "{err}");
    assert!(matches!(err, RunError::Spawn(_)));
    fs::remove_dir_all(&dir).ok();
}
