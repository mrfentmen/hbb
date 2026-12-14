//! Parity oracles for `optional-skills/finance/excel-author/scripts/recalc.py`
//! @ a6d60ed (88 LOC), ported as `hermes_tools::excel_recalc`.
//!
//! Upstream has no dedicated test file; the contract is the script itself:
//! PATH probe order, convert argv, timeout default, stderr cap, missing-file
//! and missing-binary errors, exit codes, and the pretty-printed status JSON.

use hermes_tools::excel_recalc::{
    build_convert_args, exit_code_for, expected_output_path, find_libreoffice_on_path,
    parse_cli_args, parse_timeout, recalc_with, truncate_stderr, CliError, ConvertOutcome,
    ConvertRunner, RecalcError, DEFAULT_TIMEOUT_SECS, LIBREOFFICE_CANDIDATES, STDERR_TAIL_CHARS,
    USAGE,
};
use std::path::{Path, PathBuf};
use std::time::Duration;

struct StubRunner {
    outcome: StubOutcome,
}

enum StubOutcome {
    Produced(bool),
    Failed { code: String, stderr: String },
    Timeout,
}

impl ConvertRunner for StubRunner {
    fn convert(
        &self,
        _exe: &Path,
        src: &Path,
        outdir: &Path,
        _timeout: Duration,
    ) -> Result<ConvertOutcome, RecalcError> {
        match &self.outcome {
            StubOutcome::Produced(ok) => {
                let produced = expected_output_path(src, outdir);
                if *ok {
                    Ok(ConvertOutcome::Produced(produced))
                } else {
                    // Simulate child success but file never written: still
                    // return Produced; the produced_ok hook reports absence.
                    Ok(ConvertOutcome::Produced(
                        outdir.join("__definitely_missing__.xlsx"),
                    ))
                }
            }
            StubOutcome::Failed { code, stderr } => Ok(ConvertOutcome::Failed {
                code: code.clone(),
                stderr: stderr.clone(),
            }),
            StubOutcome::Timeout => Err(RecalcError::Timeout(7)),
        }
    }
}

fn harness(
    files: &[&str],
    produced_ok: bool,
    runner: StubRunner,
    committed: &std::cell::RefCell<Vec<(PathBuf, PathBuf)>>,
) -> impl Fn(&str, u64) -> Result<String, RecalcError> + '_ {
    let existing: std::collections::HashSet<String> =
        files.iter().map(|s| s.to_string()).collect();
    move |path: &str, timeout: u64| {
        let find = || Some(PathBuf::from("/usr/bin/libreoffice"));
        let resolve = |p: &str| PathBuf::from(p);
        let exists = |p: &Path| existing.contains(&p.to_string_lossy().into_owned());
        let pok = |_: &Path| produced_ok;
        let commit = |a: &Path, b: &Path| {
            committed.borrow_mut().push((a.to_path_buf(), b.to_path_buf()));
            Ok(())
        };
        let with_outdir = |step: &dyn Fn(&Path) -> Result<String, RecalcError>| {
            step(Path::new("/tmp/recalc-td"))
        };
        recalc_with(path, timeout, &find, &runner, &resolve, &exists, &pok, &commit, &with_outdir)
    }
}

#[test]
fn libreoffice_candidates_probe_order() {
    assert_eq!(LIBREOFFICE_CANDIDATES, ["libreoffice", "soffice"]);
}

#[test]
fn find_prefers_libreoffice_over_soffice() {
    let dir = tempfile::tempdir().unwrap();
    let lo = dir.path().join("libreoffice");
    let so = dir.path().join("soffice");
    std::fs::write(&lo, "").unwrap();
    std::fs::write(&so, "").unwrap();
    let path_env = dir.path().to_string_lossy().into_owned();
    assert_eq!(
        find_libreoffice_on_path(&path_env),
        Some(lo),
        "libreoffice must win when both exist"
    );
}

#[test]
fn find_falls_back_to_soffice() {
    let dir = tempfile::tempdir().unwrap();
    let so = dir.path().join("soffice");
    std::fs::write(&so, "").unwrap();
    let path_env = dir.path().to_string_lossy().into_owned();
    assert_eq!(find_libreoffice_on_path(&path_env), Some(so));
}

#[test]
fn find_returns_none_when_neither_present() {
    let dir = tempfile::tempdir().unwrap();
    let path_env = dir.path().to_string_lossy().into_owned();
    assert_eq!(find_libreoffice_on_path(&path_env), None);
}

#[test]
fn convert_argv_matches_subprocess_list() {
    let lo = Path::new("/usr/bin/libreoffice");
    let src = Path::new("/repo/book.xlsx");
    let out = Path::new("/tmp/td");
    assert_eq!(
        build_convert_args(lo, src, out),
        vec![
            "/usr/bin/libreoffice",
            "--headless",
            "--calc",
            "--convert-to",
            "xlsx",
            "/repo/book.xlsx",
            "--outdir",
            "/tmp/td",
        ]
    );
}

#[test]
fn expected_output_is_outdir_plus_file_name() {
    assert_eq!(
        expected_output_path(Path::new("/a/book.xlsx"), Path::new("/tmp/td")),
        PathBuf::from("/tmp/td/book.xlsx")
    );
}

#[test]
fn timeout_defaults_to_sixty() {
    assert_eq!(DEFAULT_TIMEOUT_SECS, 60);
    let argv = vec!["recalc.py".to_string(), "book.xlsx".to_string()];
    assert_eq!(
        parse_cli_args(&argv).unwrap(),
        ("book.xlsx".to_string(), 60)
    );
}

#[test]
fn cli_parses_explicit_timeout_and_rejects_missing_path() {
    let argv = vec![
        "recalc.py".to_string(),
        "book.xlsx".to_string(),
        "30".to_string(),
    ];
    assert_eq!(
        parse_cli_args(&argv).unwrap(),
        ("book.xlsx".to_string(), 30)
    );
    let empty: Vec<String> = vec!["recalc.py".to_string()];
    let err = parse_cli_args(&empty).unwrap_err();
    assert_eq!(err, CliError::MissingPath);
    assert_eq!(err.exit_code(), 2);
    assert_eq!(err.message(), USAGE);
    assert_eq!(parse_timeout("nope").unwrap_err().exit_code(), 1);
}

#[test]
fn stderr_tail_caps_at_500_chars() {
    assert_eq!(STDERR_TAIL_CHARS, 500);
    let long = "e".repeat(600);
    assert_eq!(truncate_stderr(&long).chars().count(), 500);
    assert_eq!(truncate_stderr("short"), "short");
}

#[test]
fn exit_codes_match_main() {
    assert_eq!(exit_code_for(true), 0);
    assert_eq!(exit_code_for(false), 1);
}

#[test]
fn status_json_shapes_match_json_dumps() {
    let ok = hermes_tools::excel_recalc::render_success_json("/a/book.xlsx");
    let val: serde_json::Value = serde_json::from_str(&ok).unwrap();
    assert_eq!(val["status"], "success");
    assert_eq!(val["file"], "/a/book.xlsx");
    assert!(ok.contains('\n'), "indent=2 pretty print");
    let err = hermes_tools::excel_recalc::render_error_json("boom");
    let val: serde_json::Value = serde_json::from_str(&err).unwrap();
    assert_eq!(val["status"], "error");
    assert_eq!(val["error"], "boom");
}

#[test]
fn missing_file_reports_resolved_path() {
    let committed = std::cell::RefCell::new(Vec::new());
    let runner = StubRunner {
        outcome: StubOutcome::Produced(true),
    };
    let run = harness(&["/a/other.xlsx"], true, runner, &committed);
    let err = run("/a/book.xlsx", 60).unwrap_err();
    // recalc.py resolves then checks existence: "File not found: {src}".
    assert_eq!(err, RecalcError::FileNotFound("/a/book.xlsx".to_string()));
    assert!(committed.borrow().is_empty());
}

#[test]
fn missing_libreoffice_is_typed() {
    let resolve = |p: &str| PathBuf::from(p);
    let exists = |_: &Path| true;
    let pok = |_: &Path| true;
    let commit = |_: &Path, _: &Path| Ok::<(), std::io::Error>(());
    let with_outdir = |step: &dyn Fn(&Path) -> Result<String, RecalcError>| {
        step(Path::new("/tmp/td"))
    };
    let find_none = || None::<PathBuf>;
    let runner = StubRunner {
        outcome: StubOutcome::Produced(true),
    };
    let err = recalc_with(
        "book.xlsx",
        60,
        &find_none,
        &runner,
        &resolve,
        &exists,
        &pok,
        &commit,
        &with_outdir,
    )
    .unwrap_err();
    assert_eq!(err, RecalcError::LibreOfficeMissing);
    assert_eq!(
        err.to_string(),
        "libreoffice not found on PATH \u{2014} install it or recalc in a real Excel session"
    );
}

#[test]
fn success_copies_produced_over_source() {
    let committed = std::cell::RefCell::new(Vec::new());
    let runner = StubRunner {
        outcome: StubOutcome::Produced(true),
    };
    let run = harness(&["/a/book.xlsx"], true, runner, &committed);
    assert_eq!(run("/a/book.xlsx", 60).unwrap(), "/a/book.xlsx");
    let log = committed.borrow();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].1, PathBuf::from("/a/book.xlsx"));
    assert_eq!(log[0].0, PathBuf::from("/tmp/recalc-td/book.xlsx"));
}

#[test]
fn timeout_and_exit_failure_map_to_upstream_messages() {
    let committed = std::cell::RefCell::new(Vec::new());
    let runner = StubRunner {
        outcome: StubOutcome::Timeout,
    };
    let run = harness(&["/a/book.xlsx"], true, runner, &committed);
    assert_eq!(run("/a/book.xlsx", 60).unwrap_err(), RecalcError::Timeout(7));

    let committed = std::cell::RefCell::new(Vec::new());
    let runner = StubRunner {
        outcome: StubOutcome::Failed {
            code: "1".to_string(),
            stderr: "x".repeat(600),
        },
    };
    let run = harness(&["/a/book.xlsx"], true, runner, &committed);
    let err = run("/a/book.xlsx", 60).unwrap_err();
    match err {
        RecalcError::ExitFailure { code, stderr_tail } => {
            assert_eq!(code, "1");
            assert_eq!(stderr_tail.chars().count(), 500);
        }
        other => panic!("wrong variant: {other:?}"),
    }

    // Child OK but no output file: "libreoffice did not produce output file".
    let committed = std::cell::RefCell::new(Vec::new());
    let runner = StubRunner {
        outcome: StubOutcome::Produced(false),
    };
    let run = harness(&["/a/book.xlsx"], false, runner, &committed);
    assert_eq!(
        run("/a/book.xlsx", 60).unwrap_err(),
        RecalcError::NoOutput
    );
}
