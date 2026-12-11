//! Parity oracles for the move-chunk builder, mirroring
//! scripts/move/build_chunk.py @ a6d60ed (plus the `renames` helpers it
//! imports from scripts/move/renames.py @ a6d60ed).
//!
//! Tier: unit + local git fixtures (temporary repositories; no network,
//! no Python). Upstream ships no test file for this script, so every
//! oracle below is derived from the module's own contract: its docstring
//! exit codes, its regexes, its table merge, and its git/file effects.
//! The full B orchestration (shim writer, codemod, docs pass, generators)
//! needs the repository's Python environment, so it is covered here
//! through its decision helpers (summary parse, flag classes, report
//! files); end-to-end execution belongs to CI, where the real interpreters
//! exist.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use hermes_tools::move_build_chunk::{
    commit_trailer_from_body,
    current_name,
    is_flag_line,
    last_line,
    module_name_for_path,
    module_renames,
    moved_modules,
    parse_args,
    parse_codemod_summary,
    renamed_paths,
    report,
    run,
    run_command,
    tail_file,
    tool_env,
    untracked,
    update_moves_table,
    validate_root_arg,
    ArgsRequest,
    BuildChunkArgs,
    GeneratorSpec,
    ReportInput,
    ResolvedInterpreters,
    GENERATORS,
    EXIT_FAILURE,
    EXIT_GENERATOR_FAILED,
    EXIT_OK,
    EXIT_USAGE,
};

fn empty_env() -> HashMap<String, String> {
    HashMap::new()
}

fn git(repo: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(repo)
        .env("HOME", repo)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .status()
        .expect("git runs");
    assert!(status.success(), "git {args:?} failed");
}

/// Fresh repo with user config so the module's own `git commit` calls work.
fn repo_fixture(tmp: &tempfile::TempDir) -> PathBuf {
    let d = tmp.path().join("repo");
    fs::create_dir_all(&d).unwrap();
    git(&d, &["init", "-q"]);
    git(&d, &["config", "user.email", "t@t"]);
    git(&d, &["config", "user.name", "t"]);
    git(&d, &["config", "commit.gpgsign", "false"]);
    d
}

fn commit_all(repo: &Path, message: &str) {
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-q", "-m", message]);
}

fn rev_parse(repo: &Path, rev: &str) -> String {
    let out = Command::new("git")
        .args(["rev-parse", rev])
        .current_dir(repo)
        .output()
        .expect("rev-parse runs");
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

// --- Exit codes and generator table ----------------------------------------

#[test]
fn exit_status_contract() {
    assert_eq!(EXIT_OK, 0);
    assert_eq!(EXIT_FAILURE, 1);
    assert_eq!(EXIT_USAGE, 2);
    assert_eq!(EXIT_GENERATOR_FAILED, 3);
}

#[test]
fn generator_table_matches_upstream() {
    let scripts: Vec<&str> = GENERATORS.iter().map(|g| g.script).collect();
    assert_eq!(
        scripts,
        vec![
            "scripts/gen_gateway_contracts.py",
            "scripts/gen_serve_handler_ledger.py",
            "scripts/gen_plugin_api_docs.py",
            "website/scripts/generate-skill-docs.py",
            "scripts/gen_gateway_command_parity.py",
        ]
    );
    let check_only: Vec<bool> = GENERATORS.iter().map(|g| g.check_only).collect();
    assert_eq!(check_only, vec![false, false, false, false, true]);
    let last: &GeneratorSpec = GENERATORS.last().unwrap();
    assert_eq!(last.args, &["--check"]);
}

// --- last_line ---------------------------------------------------------------

#[test]
fn last_line_cases() {
    assert_eq!(last_line("a\nb\n"), "b");
    assert_eq!(last_line("a\n  \n"), "a");
    assert_eq!(last_line("  first  \nsecond   "), "second");
    assert_eq!(last_line(""), "");
    assert_eq!(last_line("   \n\t\n"), "");
    // The probe prints JSON on its own last line after other output.
    assert_eq!(
        last_line("noise\n{\"python\": \"/x\"}\n"),
        "{\"python\": \"/x\"}"
    );
}

// --- flag lines ----------------------------------------------------------------

#[test]
fn flag_line_cases() {
    assert!(is_flag_line("tools/x.py:12  E501 line too long"));
    assert!(is_flag_line("a.py:1  D47 missing mapping"));
    assert!(!is_flag_line("tools/x.py:12 E501 one space"));
    assert!(!is_flag_line("tools/x.py E501 no colon"));
    assert!(!is_flag_line("no colon double space  here"));
    assert!(!is_flag_line(""));
}

// --- codemod summary -------------------------------------------------------------

#[test]
fn codemod_summary_cases() {
    assert_eq!(
        parse_codemod_summary("rewritten=10 flagged=2 failed=0\nextra\n"),
        Some((10, 2, 0))
    );
    assert_eq!(
        parse_codemod_summary("noise\nrewritten=0 flagged=0 failed=1\n"),
        Some((0, 0, 1))
    );
    assert_eq!(parse_codemod_summary("rewritten=1 flagged=2\n"), None);
    assert_eq!(parse_codemod_summary(""), None);
}

// --- commit trailer ---------------------------------------------------------------

#[test]
fn trailer_cases() {
    assert_eq!(
        commit_trailer_from_body("subject\n\nHermes-Move: 12-foo move\n"),
        Some("12-foo move".to_string())
    );
    assert_eq!(
        commit_trailer_from_body("subject\n\nHermes-Move: 12-foo codemod\n"),
        Some("12-foo codemod".to_string())
    );
    assert_eq!(commit_trailer_from_body("subject\n\nbody\n"), None);
    assert_eq!(commit_trailer_from_body(""), None);
}

// --- ROOT validation -----------------------------------------------------------------

#[test]
fn root_validation_cases() {
    assert!(validate_root_arg("tools/x.py").is_ok());
    assert!(validate_root_arg("pkg/sub").is_ok());
    assert!(validate_root_arg("/abs/path").is_err());
    assert!(validate_root_arg("../outside").is_err());
    assert!(validate_root_arg("a/../../b").is_err());
    // A Windows drive or UNC anchor is not relative either.
    assert!(validate_root_arg("C:\\outside").is_err());
    assert!(validate_root_arg("\\\\server\\share").is_err());
}

// --- tool_env ----------------------------------------------------------------------------

#[test]
fn tool_env_puts_root_first_and_drops_duplicate_root() {
    let mut base = HashMap::new();
    base.insert("PYTHONPATH".to_string(), "/a:/root/other".to_string());
    base.insert("FOO".to_string(), "1".to_string());
    let env = tool_env(Path::new("/root"), &base, false);
    assert_eq!(env.get("PYTHONPATH").map(|s| s.as_str()), Some("/root:/a:/root/other"));
    assert_eq!(env.get("FOO").map(|s| s.as_str()), Some("1"));
}

#[test]
fn tool_env_drops_repeated_root_entry() {
    let mut base = HashMap::new();
    base.insert("PYTHONPATH".to_string(), "/root:/a".to_string());
    let env = tool_env(Path::new("/root"), &base, false);
    assert_eq!(env.get("PYTHONPATH").map(|s| s.as_str()), Some("/root:/a"));
}

#[test]
fn tool_env_isolated_sees_only_root() {
    let mut base = HashMap::new();
    base.insert("PYTHONPATH".to_string(), "/a".to_string());
    base.insert("FOO".to_string(), "1".to_string());
    let env = tool_env(Path::new("/root"), &base, true);
    assert_eq!(env.get("PYTHONPATH").map(|s| s.as_str()), Some("/root"));
    assert!(!env.contains_key("FOO"));
}

// --- interpreters JSON -----------------------------------------------------------------------

#[test]
fn interpreters_round_trip() {
    let mut env = HashMap::new();
    env.insert("VIRTUAL_ENV".to_string(), "/v".to_string());
    let r = ResolvedInterpreters {
        python: "/v/bin/python".to_string(),
        cst_python: "/c/bin/python".to_string(),
        env,
    };
    let back = ResolvedInterpreters::from_value(&r.to_value()).unwrap();
    assert_eq!(back, r);
}

#[test]
fn interpreters_reject_missing_keys() {
    let bad = serde_json::json!({"python": "/x"});
    assert!(ResolvedInterpreters::from_value(&bad).is_err());
}

#[test]
fn resolve_with_overrides_needs_no_subprocess() {
    let exe = std::env::current_exe()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let r = hermes_tools::move_build_chunk::resolve_interpreters(
        Path::new("/nonexistent-root"),
        None,
        Some(&exe),
        Some(&exe),
        &empty_env(),
    )
    .unwrap();
    assert_eq!(r.python, exe);
    assert_eq!(r.cst_python, exe);
    assert!(r.env.is_empty());
}

// --- renames helpers -----------------------------------------------------------------------------

#[test]
fn current_name_cases() {
    let mut renames = HashMap::new();
    renames.insert("a".to_string(), "x".to_string());
    renames.insert("a.b".to_string(), "y".to_string());
    // Longest dotted prefix wins; the untouched suffix is preserved.
    assert_eq!(
        current_name("a.b.c", &renames),
        Some("y.c".to_string())
    );
    assert_eq!(current_name("a.z", &renames), Some("x.z".to_string()));
    assert_eq!(current_name("q", &renames), None);
    assert_eq!(current_name("a", &renames), Some("x".to_string()));
}

#[test]
fn module_name_cases() {
    let mut packages = HashSet::new();
    packages.insert("pkg".to_string());
    // Inside a package the import root is the nearest parent without __init__.
    assert_eq!(module_name_for_path("pkg/a.py", &packages), "pkg.a");
    assert_eq!(module_name_for_path("pkg/__init__.py", &packages), "pkg");
    assert_eq!(module_name_for_path("top.py", &packages), "top");
    assert_eq!(
        module_name_for_path("hermes_agent/pkg/a.py", &packages),
        "hermes_agent.pkg.a"
    );
}

#[test]
fn renamed_paths_pairs_by_directory_for_init_files() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = repo_fixture(&tmp);
    fs::create_dir_all(repo.join("pkg")).unwrap();
    fs::write(repo.join("pkg/a.py"), "x = 1\n").unwrap();
    fs::write(repo.join("pkg/__init__.py"), "").unwrap();
    commit_all(&repo, "init");
    git(&repo, &["mv", "pkg", "newpkg"]);
    git(&repo, &["commit", "-q", "-m", "move"]);
    let head = rev_parse(&repo, "HEAD");

    let mut renamed = renamed_paths(&repo, &head, &empty_env()).unwrap();
    renamed.sort();
    assert_eq!(
        renamed,
        vec![
            ("pkg/__init__.py".to_string(), "newpkg/__init__.py".to_string()),
            ("pkg/a.py".to_string(), "newpkg/a.py".to_string()),
        ]
    );

    let modules = moved_modules(&repo, &head, &empty_env()).unwrap();
    assert_eq!(
        modules.get("pkg.a"),
        Some(&("newpkg.a".to_string(), "newpkg/a.py".to_string()))
    );
    // The package itself renamed too (its __init__ moved with the folder).
    assert_eq!(
        modules.get("pkg"),
        Some(&("newpkg".to_string(), "newpkg/__init__.py".to_string()))
    );

    // Prefix pruning: the package maps once by its prefix; the module that
    // kept its place under it adds no entry (renames.module_renames).
    let renames = module_renames(&repo, &head, &empty_env()).unwrap();
    assert_eq!(renames, HashMap::from([("pkg".to_string(), "newpkg".to_string())]));
}

#[test]
fn update_moves_table_merges_and_follows() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = repo_fixture(&tmp);
    fs::create_dir_all(repo.join("mid")).unwrap();
    fs::create_dir_all(repo.join("hermes_agent/compat")).unwrap();
    fs::write(repo.join("mid/mod.py"), "x = 1\n").unwrap();
    fs::write(repo.join("mid/__init__.py"), "x = 1\n").unwrap();
    fs::write(
        repo.join("hermes_agent/compat/moves.py"),
        "MOVES: dict[str, str] = {\n    \"old.mod\": \"mid.mod\",\n}\n",
    )
    .unwrap();
    commit_all(&repo, "init");
    fs::create_dir_all(repo.join("final")).unwrap();
    git(&repo, &["mv", "mid/mod.py", "final/mod.py"]);
    git(&repo, &["commit", "-q", "-m", "move"]);

    let summary = update_moves_table(&repo, &empty_env()).unwrap();
    assert_eq!(summary, "MOVES += 1");
    assert_eq!(
        fs::read_to_string(repo.join("hermes_agent/compat/moves.py")).unwrap(),
        "MOVES: dict[str, str] = {\n    \"mid.mod\": \"final.mod\",\n    \"old.mod\": \"final.mod\",\n}\n"
    );
}

#[test]
fn update_moves_table_refuses_unknown_shape() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = repo_fixture(&tmp);
    fs::create_dir_all(repo.join("hermes_agent/compat")).unwrap();
    fs::write(
        repo.join("hermes_agent/compat/moves.py"),
        "# no table here\n",
    )
    .unwrap();
    assert!(update_moves_table(&repo, &empty_env()).is_err());
}

// --- move_roots -------------------------------------------------------------------------------------

#[test]
fn move_roots_rejects_bad_roots_before_touching_git() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = repo_fixture(&tmp);
    let err = hermes_tools::move_build_chunk::move_roots(
        &repo,
        "01-x",
        &["/abs".to_string()],
        &empty_env(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("relative"));
    let err = hermes_tools::move_build_chunk::move_roots(
        &repo,
        "01-x",
        &["gone.py".to_string()],
        &empty_env(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("no such root"));
}

#[test]
fn move_roots_moves_file_and_records_moves() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = repo_fixture(&tmp);
    fs::create_dir_all(repo.join("pkg")).unwrap();
    fs::create_dir_all(repo.join("hermes_agent/compat")).unwrap();
    fs::write(repo.join("pkg/a.py"), "x = 1\n").unwrap();
    fs::write(repo.join("pkg/__init__.py"), "x = 1\n").unwrap();
    fs::write(
        repo.join("hermes_agent/compat/moves.py"),
        "MOVES: dict[str, str] = {\n}\n",
    )
    .unwrap();
    commit_all(&repo, "init");

    let summary = hermes_tools::move_build_chunk::move_roots(
        &repo,
        "01-x",
        &["pkg/a.py".to_string()],
        &empty_env(),
    )
    .unwrap();
    assert_eq!(summary, "MOVES += 1");
    assert!(repo.join("hermes_agent/pkg/a.py").is_file());
    assert!(!repo.join("pkg/a.py").exists());
    assert_eq!(
        fs::read_to_string(repo.join("hermes_agent/compat/moves.py")).unwrap(),
        "MOVES: dict[str, str] = {\n    \"pkg.a\": \"hermes_agent.pkg.a\",\n}\n"
    );
    // Commit A carries the move trailer.
    let body = Command::new("git")
        .args(["log", "-1", "--format=%B"])
        .current_dir(&repo)
        .output()
        .unwrap();
    let body = String::from_utf8(body.stdout).unwrap();
    assert!(body.contains("Hermes-Move: 01-x move"));
}

// --- untracked / tail / report ------------------------------------------------------------------------------

#[test]
fn untracked_lists_only_untracked() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = repo_fixture(&tmp);
    fs::write(repo.join("tracked.py"), "x\n").unwrap();
    commit_all(&repo, "init");
    fs::write(repo.join("new.py"), "y\n").unwrap();
    let set = untracked(&repo, &empty_env()).unwrap();
    assert_eq!(set, HashSet::from(["new.py".to_string()]));
}

#[test]
fn tail_file_cases() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("t.log");
    fs::write(&file, "l1\nl2\nl3\nl4\nl5\n").unwrap();
    assert_eq!(tail_file(&file, 2), "l4 l5");
    assert_eq!(tail_file(&file, 9), "l1 l2 l3 l4 l5");
    assert_eq!(tail_file(&tmp.path().join("missing.log"), 2), "");
}

#[test]
fn report_writes_summary_and_flag_classes() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = repo_fixture(&tmp);
    fs::write(repo.join("f.py"), "x = 1\n").unwrap();
    commit_all(&repo, "a");
    let commit_a = rev_parse(&repo, "HEAD");
    fs::write(repo.join("f.py"), "x = 2\n").unwrap();
    commit_all(&repo, "b");
    let commit_b = rev_parse(&repo, "HEAD");

    let log_dir = tmp.path().join("logs");
    fs::create_dir_all(&log_dir).unwrap();
    fs::write(log_dir.join("codemod.log"), "run\nrewritten=3 flagged=3 failed=0\n").unwrap();
    fs::write(log_dir.join("docs.log"), "d1\nd2\nd3\n").unwrap();
    fs::write(
        log_dir.join("shims.log"),
        "wrote a.py\nwrote b.py\ndeleted c.py\n",
    )
    .unwrap();
    let codemod_out = "a.py:1  CLASS1 msg\nb.py:2  CLASS1 msg\nc.py:3  CLASS2 m\nrewritten=3 flagged=3 failed=0\n";
    let times = vec![
        ("shims".to_string(), 0.4),
        ("codemod".to_string(), 61.6),
    ];
    report(&ReportInput {
        root: &repo,
        name: "01-x",
        commit_a: &commit_a,
        commit_b: &commit_b,
        log_dir: &log_dir,
        codemod_out,
        times: &times,
        extra_env: &empty_env(),
    })
    .unwrap();

    assert_eq!(
        fs::read_to_string(log_dir.join("summary.txt")).unwrap(),
        format!(
            "NN=01-x A={commit_a} B={commit_b}\n\
             moved=0 files_changed_B=1 py_changed_B=1 flagged=3\n\
             codemod: run rewritten=3 flagged=3 failed=0\n\
             docs: d1 d2 d3\n\
             shims: 2 written, 1 deleted\n\
             time: shims=0s codemod=62s\n"
        )
    );
    assert_eq!(
        fs::read_to_string(log_dir.join("flag-classes.txt")).unwrap(),
        "      2 CLASS1\n      1 CLASS2\n"
    );
}

// --- run_command / git probes ------------------------------------------------------------------------------------

#[test]
fn run_command_reports_git_version() {
    let tmp = tempfile::tempdir().unwrap();
    let out = run_command(
        "git",
        &["--version".to_string()],
        tmp.path(),
        &empty_env(),
        None,
        true,
    )
    .unwrap();
    assert_eq!(out.returncode, 0);
    assert!(out.stdout.contains("git version"));
}

#[test]
fn run_command_check_refuses_and_appends_log() {
    let tmp = tempfile::tempdir().unwrap();
    let log = tmp.path().join("err.log");
    let err = run_command(
        "git",
        &["bogus-subcommand-xyz".to_string()],
        tmp.path(),
        &empty_env(),
        Some(&log),
        true,
    )
    .unwrap_err();
    assert!(err.to_string().contains("exited"));
    assert!(fs::read_to_string(&log).unwrap().contains("bogus-subcommand-xyz"));
}

// --- parse_args ---------------------------------------------------------------------------------------------------------

#[test]
fn parse_args_full_form() {
    let argv = vec![
        "01-x".to_string(),
        "tools/a.py".to_string(),
        "tools/b".to_string(),
        "--log-dir".to_string(),
        "/tmp/logs".to_string(),
        "--only-a".to_string(),
        "--python".to_string(),
        "/v/bin/python".to_string(),
        "--cst-python=/c/bin/python".to_string(),
    ];
    assert_eq!(
        parse_args(&argv),
        Ok(ArgsRequest::Run(BuildChunkArgs {
            name: "01-x".to_string(),
            roots: vec!["tools/a.py".to_string(), "tools/b".to_string()],
            log_dir: Some(PathBuf::from("/tmp/logs")),
            only_a: true,
            from_a: false,
            python: Some("/v/bin/python".to_string()),
            cst_python: Some("/c/bin/python".to_string()),
        }))
    );
}

#[test]
fn parse_args_usage_cases() {
    assert!(parse_args(&[]).is_err());
    assert!(parse_args(&["--bogus".to_string()]).is_err());
    assert!(parse_args(&["--log-dir".to_string()]).is_err());
    assert!(parse_args(&["-h".to_string()]) == Ok(ArgsRequest::Help));
    assert!(parse_args(&["--help".to_string()]) == Ok(ArgsRequest::Help));
}

// --- run() entry --------------------------------------------------------------------------------------------------------------

#[test]
fn run_outside_repo_refuses() {
    let tmp = tempfile::tempdir().unwrap();
    let plain = tmp.path().join("plain");
    fs::create_dir_all(&plain).unwrap();
    assert_eq!(run(&["01-x".to_string()], &plain, &empty_env()), EXIT_FAILURE);
}

#[test]
fn run_help_in_repo_exits_zero() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = repo_fixture(&tmp);
    assert_eq!(
        run(&["--help".to_string()], &repo, &empty_env()),
        EXIT_OK
    );
}
