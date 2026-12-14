//! Parity oracles for `scripts/check_detached_spawns.py` @ a6d60ed.
//!
//! Upstream oracle: `tests/scripts/test_check_detached_spawns.py`.
//! Unit tiers pin every flagged/clean shape from the upstream parametrize
//! blocks, the marker-with-reason rule, and the scope exclusions; the
//! integration tiers replay the upstream file-based red/green cases and the
//! baseline decision table against temp dirs (no mocks, no git needed —
//! explicit paths mirror upstream `scan` with explicit paths).

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use hermes_tools::check_detached_spawns::{
    EXIT_ERROR, EXIT_OK, EXIT_VIOLATIONS, HELPER_FILES, MARKER, SCAN_ROOT_FILES, SCAN_TREES,
    SKIP_PARTS, baseline, detach_lines, evaluate, format_baseline, in_scope, is_marked,
    scan_files, scan_texts,
};

// TIER: unit — every upstream flagged shape reports line 1.
// PARITY: test_detached_shapes_are_flagged @ a6d60ed.
#[test]
fn unit_flagged_shapes_report_line_1() {
    let cases = [
        "subprocess.Popen(argv, start_new_session=True)",
        "subprocess.Popen(argv, start_new_session=flag)",
        'kwargs = {"start_new_session": True}',
        'kwargs["start_new_session"] = True',
        "subprocess.Popen(argv, process_group=0)",
        'kwargs = {"process_group": 0}',
        'kwargs["process_group"] = 0',
        "subprocess.Popen(argv, preexec_fn=os.setsid)",
        "subprocess.Popen(argv, preexec_fn=lambda: os.setpgid(0, 0))",
        "os.setpgrp()",
        "subprocess.Popen(argv, **windows_detach_popen_kwargs())",
        "subprocess.Popen(argv, **_subprocess_compat.windows_detach_popen_kwargs())",
    ];
    for src in cases {
        assert_eq!(detach_lines(src), vec![1], "flagged: {src}");
    }
}

// TIER: unit — every upstream clean shape stays silent.
// PARITY: test_non_detached_shapes_are_not_flagged @ a6d60ed.
#[test]
fn unit_clean_shapes_stay_silent() {
    let cases = [
        "subprocess.Popen(argv)",
        "subprocess.Popen(argv, start_new_session=False)",
        'kwargs = {"start_new_session": False}',
        'kwargs["start_new_session"] = False',
        "subprocess.Popen(argv, process_group=None)",
        "spawn_owned(argv, purpose='x')",
        "# start_new_session=True in a comment",
        'doc = "os.setsid in a string"',
    ];
    for src in cases {
        assert!(detach_lines(src).is_empty(), "clean: {src}");
    }
}

// TIER: unit — value rules: only None keeps process_group home; only
// False/None/zero keeps start_new_session home.
// PARITY: `_detaches`/`_is_false` @ a6d60ed.
#[test]
fn unit_value_rules_match_upstream() {
    for src in [
        "f(a, process_group=None)",
        "f(a, start_new_session=False)",
        "f(a, start_new_session=None)",
        "f(a, start_new_session=0)",
        "f(a, start_new_session=0.0)",
        "f(a, start_new_session=(False))",
        "f(a, start_new_session=(True))",
        'f(a, start_new_session=False)  # trailing comment',
        "def f(start_new_session=True):\n    return 1\n",
        "def f(start_new_session=False):\n    return 1\n",
    ] {
        assert!(detach_lines(src).is_empty(), "attached: {src}");
    }
    for src in [
        "f(a, process_group=False)",
        "f(a, process_group=0)",
        "f(a, process_group=flag)",
        "f(a, start_new_session=True)",
        "f(a, start_new_session=0j or True)",
        "f(a, start_new_session=None if c else True)",
    ] {
        assert_eq!(detach_lines(src), vec![1], "detached: {src}");
    }
}

// TIER: unit — dict/subscript edges: exact-literal exemption, `==` is a
// comparison, `def` defaults are not call keywords.
// PARITY: Dict/Assign branches of `detach_lines` @ a6d60ed.
#[test]
fn unit_dict_and_subscript_edges() {
    assert!(detach_lines("d = {\"process_group\": None}").is_empty());
    assert_eq!(detach_lines("d = {\"process_group\": 0}"), vec![1]);
    assert!(detach_lines("kwargs[\"process_group\"] = None").is_empty());
    assert_eq!(detach_lines("d[\"process_group\"] == None"), Vec::<usize>::new());
    assert_eq!(
        detach_lines("kwargs[\"start_new_session\"] = False"),
        Vec::<usize>::new()
    );
    assert_eq!(
        detach_lines("if d[\"start_new_session\"] == True:\n    pass\n"),
        Vec::<usize>::new()
    );
}

// TIER: unit — receiver/call edges: bare `os` only, `def` is not a call.
// PARITY: `_is_os_detach`/`_is_detach_helper_call` @ a6d60ed.
#[test]
fn unit_receiver_and_call_edges() {
    assert_eq!(detach_lines("x = os.setsid\n"), vec![1]);
    assert!(detach_lines("x = holder.os.setsid\n").is_empty());
    assert!(detach_lines("def windows_detach_popen_kwargs():\n    return {}\n").is_empty());
    assert!(detach_lines("def popen_detached():\n    pass\n").is_empty());
    assert_eq!(detach_lines("kw = windows_detach_popen_kwargs()\n"), vec![1]);
    assert_eq!(detach_lines("kw = popen_detached()\n"), vec![1]);
    assert!(detach_lines("kw = windows_detach_popen_kwargs\n").is_empty());
}

// TIER: unit — multiline attribution (value line) and same-line dedup.
// PARITY: `node.value.lineno` / `sorted(lines)` @ a6d60ed.
#[test]
fn unit_multiline_values_and_dedup() {
    let src = "subprocess.Popen(\n    argv,\n    start_new_session=True,\n)\n";
    assert_eq!(detach_lines(src), vec![3]);
    let dupe = "subprocess.Popen(a, start_new_session=True, process_group=0)\n";
    assert_eq!(detach_lines(dupe), vec![1]);
    let two = "a = 1\nsubprocess.Popen(a, start_new_session=True)\nos.setpgrp()\n";
    assert_eq!(detach_lines(two), vec![2, 3]);
}

// TIER: unit — a marker without a reason does not opt out.
// PARITY: test_a_marker_without_a_reason_does_not_opt_out @ a6d60ed.
#[test]
fn unit_marker_needs_a_reason() {
    let files = [(
        "tools/x.py",
        "subprocess.Popen(a, start_new_session=True)  # detached-spawn: ok\n\
         subprocess.Popen(b, start_new_session=True)  # detached-spawn: ok —\n\
         subprocess.Popen(c, start_new_session=True)  # detached-spawn: ok - restart watcher, outlives us\n",
    )];
    let hits = scan_texts(&files);
    let lines: Vec<usize> = hits["tools/x.py"].iter().map(|(n, _)| *n).collect();
    assert_eq!(lines, vec![1, 2]);
}

// TIER: unit — the marker works on the finding line or the line above, and
// nothing else opts out.
// PARITY: test_marker_on_the_line_or_above_opts_out_and_nothing_else_does @ a6d60ed.
#[test]
fn unit_marker_on_line_or_above_opts_out() {
    let body = "import os, subprocess\n\
                subprocess.Popen(a, start_new_session=True)  # detached-spawn: ok — awaited, group-killed\n\
                # detached-spawn: ok — outlives its owner on purpose\n\
                subprocess.Popen(b, start_new_session=True)\n\
                # an unrelated comment\n\
                subprocess.Popen(c, start_new_session=True)\n";
    let hits = scan_texts(&[("tools/x.py", body)]);
    let lines: Vec<usize> = hits["tools/x.py"].iter().map(|(n, _)| *n).collect();
    assert_eq!(lines, vec![6]);
    assert!(is_marked(
        &["subprocess.Popen(a, start_new_session=True)  # detached-spawn: ok — x"],
        1
    ));
    assert!(!is_marked(&["subprocess.Popen(a, start_new_session=True)"], 1));
    assert!(!is_marked(&["subprocess.Popen(a, start_new_session=True)"], 0));
}

// TIER: unit — file-based replay of the marker test through explicit paths.
// PARITY: `mod.scan([f], root=tmp_path)` @ a6d60ed.
#[test]
fn integration_marker_replay_through_files() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join("tools");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("x.py");
    fs::write(
        &file,
        "import os, subprocess\n\
         subprocess.Popen(a, start_new_session=True)  # detached-spawn: ok — awaited, group-killed\n\
         # detached-spawn: ok — outlives its owner on purpose\n\
         subprocess.Popen(b, start_new_session=True)\n\
         # an unrelated comment\n\
         subprocess.Popen(c, start_new_session=True)\n",
    )
    .unwrap();
    let hits = scan_files(&[file], root);
    let lines: Vec<usize> = hits["tools/x.py"].iter().map(|(n, _)| *n).collect();
    assert_eq!(lines, vec![6]);
}

// TIER: unit — tests and the owned-child helper are out of scope.
// PARITY: test_tests_and_the_helper_are_out_of_scope @ a6d60ed.
#[test]
fn unit_scope_excludes_tests_and_helper() {
    let files = [
        ("tests/tools/test_x.py", "subprocess.Popen(a, start_new_session=True)\n"),
        ("tools/test_y.py", "subprocess.Popen(a, start_new_session=True)\n"),
        (
            "hermes_cli/process_identity.py",
            "subprocess.Popen(a, start_new_session=True)\n",
        ),
        (
            "tools/evals/x.py",
            "subprocess.Popen(a, start_new_session=True)\n",
        ),
        (
            "tools/node_modules/x.py",
            "subprocess.Popen(a, start_new_session=True)\n",
        ),
        ("tools/new.py", "subprocess.Popen(a, start_new_session=True)\n"),
    ];
    let hits = scan_texts(&files);
    assert_eq!(hits.len(), 1);
    assert!(hits.contains_key("tools/new.py"));
    assert!(in_scope("tools/new.py"));
    assert!(!in_scope("tests/tools/test_x.py"));
    assert!(!in_scope("tools/test_y.py"));
    assert!(!in_scope("hermes_cli/process_identity.py"));
    assert!(!in_scope("tools/evals/x.py"));
    assert_eq!(HELPER_FILES, &["hermes_cli/process_identity.py"]);
    assert!(SCAN_TREES.contains(&"tools"));
    assert!(SCAN_ROOT_FILES.contains(&"cli.py"));
    assert!(SKIP_PARTS.contains(&"tests"));
    assert_eq!(MARKER, "detached-spawn: ok");
}

// TIER: integration — a new unmarked spawn is a problem (exit 1); a marked
// one is clean (exit 0).
// PARITY: test_a_new_unmarked_spawn_fails_main_and_a_marked_one_passes @ a6d60ed.
#[test]
fn integration_unmarked_problem_marked_clean() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join("tools");
    fs::create_dir_all(&dir).unwrap();
    let file: PathBuf = dir.join("new.py");
    fs::write(&file, "subprocess.Popen(a, start_new_session=True)\n").unwrap();
    let red = scan_files(&[file.clone()], root);
    let (problems, _) = evaluate(&red, &baseline());
    assert_eq!(problems.len(), 1);
    assert!(problems[0].starts_with("tools/new.py:1:"));
    assert!(problems[0].contains("subprocess.Popen(a, start_new_session=True)"));
    let exit_red = if problems.is_empty() {
        EXIT_OK
    } else {
        EXIT_VIOLATIONS
    };
    assert_eq!(exit_red, 1);

    fs::write(
        &file,
        "subprocess.Popen(a, start_new_session=True)  # detached-spawn: ok — test\n",
    )
    .unwrap();
    let green = scan_files(&[file], root);
    let (problems, _) = evaluate(&green, &baseline());
    assert!(problems.is_empty());
    assert_eq!(EXIT_OK, 0);
    assert_eq!(EXIT_ERROR, 2);
}

// TIER: unit — the baseline is empty and its format/advisory table matches.
// PARITY: `_BASELINE == {}`, `_format_baseline`, strict-baseline advisories @ a6d60ed.
#[test]
fn unit_baseline_empty_format_and_advisories() {
    assert!(baseline().is_empty());
    let mut hits: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
    hits.insert(
        "tools/x.py".to_string(),
        vec![(2, "subprocess.Popen(a, start_new_session=True)".to_string())],
    );
    assert_eq!(
        format_baseline(&hits),
        "_BASELINE: dict[str, int] = {\n    \"tools/x.py\": 1,\n}"
    );
    let (problems, advisories) = evaluate(&hits, &baseline());
    assert_eq!(problems.len(), 1);
    assert!(advisories.is_empty());

    let mut overstated: BTreeMap<String, usize> = BTreeMap::new();
    overstated.insert("tools/x.py".to_string(), 3);
    overstated.insert("tools/gone.py".to_string(), 1);
    let (problems, advisories) = evaluate(&hits, &overstated);
    assert!(problems.is_empty());
    assert_eq!(advisories.len(), 2);
    assert!(advisories[0].contains("1 detached spawn(s) left, _BASELINE says 3"));
    assert!(advisories[1].contains("tools/gone.py: listed in _BASELINE but clean (or gone)"));
}

// TIER: unit — non-Python files and unreadable paths are skipped, never errors.
// PARITY: `path.suffix != ".py"` skip and `OSError: continue` @ a6d60ed.
#[test]
fn unit_non_python_and_missing_paths_skip() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let txt = root.join("notes.txt");
    fs::write(&txt, "subprocess.Popen(a, start_new_session=True)\n").unwrap();
    let missing = root.join("nope.py");
    let hits = scan_files(&[txt, missing], root);
    assert!(hits.is_empty());
}
