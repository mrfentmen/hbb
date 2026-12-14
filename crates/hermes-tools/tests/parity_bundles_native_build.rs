//! Parity oracles for `scripts/bundles/native_build.py` @ a6d60ed.
//! Upstream tests: `tests/scripts/test_native_build.py` (payload transport
//! needs no desktop inputs, worker toolchain mapping, minimal-preparation
//! CLI consume). The heavy staging tests in `test_bundle_native.py` target
//! `scripts/bundles/native.py`, not this module.

use std::path::PathBuf;

use hermes_tools::bundles_native_build::{
    claim_work_dir, decide_cli, failure_line, has_symlink_component, lexical_absolute,
    validate_roots, CliDecision, CliOpts, NativeBuildError, WorkerRequest,
};

fn roots(
    source: &str,
    work: &str,
    cache: &str,
    out: &str,
) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    (
        PathBuf::from(source),
        PathBuf::from(work),
        PathBuf::from(cache),
        PathBuf::from(out),
    )
}

#[test]
fn disjoint_absolute_roots_validate() {
    let (s, w, c, o) = roots("/repo", "/w", "/c", "/o");
    let validated = validate_roots(&s, &w, &c, &o).expect("disjoint roots");
    assert_eq!(validated.source, PathBuf::from("/repo"));
    assert_eq!(validated.work, PathBuf::from("/w"));
}

#[test]
fn source_inside_output_is_rejected() {
    // prepare: "native build output must not contain the source checkout".
    let (s, w, c, o) = roots("/o/repo", "/w", "/c", "/o");
    assert_eq!(
        validate_roots(&s, &w, &c, &o),
        Err(NativeBuildError::SourceInsideOutput)
    );
}

#[test]
fn nested_work_and_cache_are_rejected() {
    // prepare: "native work, cache and output must be separate directories".
    let (s, w, c, o) = roots("/repo", "/x/work", "/x", "/o");
    assert_eq!(
        validate_roots(&s, &w, &c, &o),
        Err(NativeBuildError::OverlappingDirs)
    );
    let (s, w, c, o) = roots("/repo", "/x", "/x", "/o");
    assert_eq!(
        validate_roots(&s, &w, &c, &o),
        Err(NativeBuildError::OverlappingDirs)
    );
}

#[test]
fn fresh_work_dir_is_claimed_with_owner_marker() {
    let dir = tempfile::tempdir().expect("tempdir");
    let work = dir.path().join("work");
    let source = lexical_absolute(dir.path());
    claim_work_dir(&work, &source).expect("fresh claim");
    let marker = std::fs::read_to_string(work.join(".native-preparation")).expect("marker");
    assert_eq!(marker, source.to_string_lossy());
    // Same checkout re-claims cleanly.
    claim_work_dir(&work, &source).expect("re-claim");
}

#[test]
fn foreign_work_dir_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).expect("mkdir");
    std::fs::write(work.join(".native-preparation"), "/other/checkout").expect("write");
    let source = lexical_absolute(dir.path());
    assert_eq!(
        claim_work_dir(&work, &source),
        Err(NativeBuildError::WorkOwnedByOther)
    );
}

#[test]
fn owner_marker_tolerates_bom_like_utf8_sig() {
    // Upstream reads the marker with utf-8-sig.
    let dir = tempfile::tempdir().expect("tempdir");
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).expect("mkdir");
    let source = lexical_absolute(dir.path());
    std::fs::write(
        work.join(".native-preparation"),
        format!("\u{FEFF}{}", source.to_string_lossy()),
    )
    .expect("write");
    claim_work_dir(&work, &source).expect("BOM-tolerant claim");
}

#[test]
fn worker_request_round_trips_upstream_keys() {
    // prepare writes {"source","work","cache","out","ref"} via pm.lock._write.
    let req = WorkerRequest {
        source: PathBuf::from("/repo"),
        work: PathBuf::from("/w"),
        cache: PathBuf::from("/c"),
        out: PathBuf::from("/o"),
        revision: "a".repeat(40),
    };
    let json = req.to_json();
    assert_eq!(json["ref"], serde_json::Value::String("a".repeat(40)));
    let back = WorkerRequest::from_json(&json).expect("parse");
    assert_eq!(back, req);
}

#[test]
fn worker_request_maps_toolchain_cache_to_native_kwargs() {
    // test_native_build.py: prepare_in_worker maps env UV_CACHE_DIR and
    // cache/tools into prepare_native kwargs.
    let req = WorkerRequest {
        source: PathBuf::from("/repo"),
        work: PathBuf::from("/w"),
        cache: PathBuf::from("/c"),
        out: PathBuf::from("/o"),
        revision: "a".repeat(40),
    };
    let uv_cache = PathBuf::from("/native-wheel-identity");
    let args = req.prepare_native_args(&uv_cache);
    assert_eq!(args.source, PathBuf::from("/repo"));
    assert_eq!(args.out, PathBuf::from("/o"));
    assert_eq!(args.revision, "a".repeat(40));
    assert_eq!(args.uv_cache_dir, uv_cache);
    assert_eq!(args.tools, PathBuf::from("/c/tools"));
}

#[test]
fn worker_mode_requires_request() {
    let opts = CliOpts {
        worker: true,
        ..Default::default()
    };
    assert_eq!(
        decide_cli(&opts),
        Err(NativeBuildError::Cli(
            "worker requires --request".to_string()
        ))
    );
}

#[test]
fn request_is_worker_only() {
    let opts = CliOpts {
        request: Some("{}".to_string()),
        ..Default::default()
    };
    assert_eq!(
        decide_cli(&opts),
        Err(NativeBuildError::Cli("--request is worker-only".to_string()))
    );
}

#[test]
fn prepared_supplies_complete_request() {
    // --prepared with any preparation flag is a usage error.
    let opts = CliOpts {
        prepared: Some(PathBuf::from("/o.prepared.json")),
        source: Some(PathBuf::from("/repo")),
        ..Default::default()
    };
    assert_eq!(
        decide_cli(&opts),
        Err(NativeBuildError::Cli(
            "--prepared supplies the complete native build request".to_string()
        ))
    );
    let opts = CliOpts {
        prepared: Some(PathBuf::from("/o.prepared.json")),
        ..Default::default()
    };
    assert_eq!(
        decide_cli(&opts),
        Ok(CliDecision::FinishPrepared(PathBuf::from(
            "/o.prepared.json"
        )))
    );
}

#[test]
fn preparation_needs_all_four_roots_and_defaults_to_head() {
    let partial = CliOpts {
        source: Some(PathBuf::from("/repo")),
        ..Default::default()
    };
    assert_eq!(
        decide_cli(&partial),
        Err(NativeBuildError::Cli(
            "preparation requires --source, --work, --cache and --out".to_string()
        ))
    );
    let full = CliOpts {
        source: Some(PathBuf::from("/repo")),
        work: Some(PathBuf::from("/w")),
        cache: Some(PathBuf::from("/c")),
        out: Some(PathBuf::from("/o")),
        ..Default::default()
    };
    assert_eq!(
        decide_cli(&full),
        Ok(CliDecision::PrepareAndFinish {
            source: PathBuf::from("/repo"),
            work: PathBuf::from("/w"),
            cache: PathBuf::from("/c"),
            out: PathBuf::from("/o"),
            revision_ref: "HEAD".to_string(),
            prepare_only: false,
        })
    );
    let pinned = CliOpts {
        commit: Some("abc123".to_string()),
        ref_: Some("main".to_string()),
        source: Some(PathBuf::from("/repo")),
        work: Some(PathBuf::from("/w")),
        cache: Some(PathBuf::from("/c")),
        out: Some(PathBuf::from("/o")),
        prepare_only: true,
        ..Default::default()
    };
    // --commit wins over --ref, mirroring `args.commit or args.ref or "HEAD"`.
    match decide_cli(&pinned) {
        Ok(CliDecision::PrepareAndFinish {
            revision_ref,
            prepare_only,
            ..
        }) => {
            assert_eq!(revision_ref, "abc123");
            assert!(prepare_only);
        }
        other => panic!("unexpected decision: {other:?}"),
    }
}

#[test]
fn failure_line_matches_parser_exit_prefix() {
    // main: parser.exit(1, f"native build: {exc}\n").
    let err = NativeBuildError::WorkOwnedByOther;
    assert_eq!(
        failure_line(&err),
        "native build: native work directory is not owned by this checkout\n"
    );
}

#[test]
fn revision_probe_fails_outside_a_checkout() {
    let dir = tempfile::tempdir().expect("tempdir");
    let err = hermes_tools::bundles_native_build::resolve_revision(dir.path(), "HEAD")
        .expect_err("no git checkout");
    assert!(matches!(err, NativeBuildError::GitFailed(_, _)));
}

#[cfg(unix)]
#[test]
fn symlinked_root_is_rejected_before_any_writes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("real");
    std::fs::create_dir_all(&target).expect("mkdir");
    let link = dir.path().join("link-out");
    std::os::unix::fs::symlink(&target, &link).expect("symlink");
    assert!(has_symlink_component(&link));
    let (s, w, c, _) = roots("/repo", "/w", "/c", "/o");
    assert_eq!(
        validate_roots(&s, &w, &c, &link),
        Err(NativeBuildError::SymlinkedRoots)
    );
}
