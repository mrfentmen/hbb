//! Parity oracles for `scripts/check_subprocess_stdin.py` @ a6d60ed.
//! Upstream pytest wrapper: `tests/tools/test_subprocess_stdin_guard.py`.
//! The repo-walk test (`test_all_tui_subprocess_calls_have_stdin`) needs the
//! checkout on disk, so here the policy surface (dirs, allowlist, marker,
//! exit codes) is asserted as constants and the decidable core
//! (`find_subprocess_calls`) is oracle-tested case by case.

use hermes_tools::check_subprocess_stdin::{
    find_subprocess_calls, is_inheriting_call, is_known_safe, is_plugin_test_file,
    relative_has_skip_dir, EXEMPT_MARKER, EXIT_ERROR, EXIT_OK, EXIT_VIOLATIONS, FIX_HINT,
    KNOWN_SAFE, SKIP_DIRS, TUI_CONTEXT_DIRS,
};

#[test]
fn policy_constants_match_upstream() {
    assert_eq!(
        TUI_CONTEXT_DIRS,
        &[
            "agent/",
            "tools/",
            "browser/",
            "speech/",
            "approval/",
            "bots/",
            "terminal_backends/",
            "plugins/",
            "tui_gateway/",
            "optional-skills/",
        ]
    );
    assert_eq!(
        KNOWN_SAFE,
        &[
            "agent/shell_hooks.py",
            "plugins/security-guidance/patterns.py",
        ]
    );
    assert_eq!(EXEMPT_MARKER, "noqa: subprocess-stdin");
    assert_eq!(SKIP_DIRS, &["tests"]);
    assert_eq!(FIX_HINT, "Add stdin=subprocess.DEVNULL to each call above.");
    assert_eq!((EXIT_OK, EXIT_VIOLATIONS, EXIT_ERROR), (0, 1, 2));
    for attr in ["run", "Popen", "call", "check_output", "check_call"] {
        assert!(is_inheriting_call("subprocess", attr), "{attr}");
    }
    assert!(is_inheriting_call("os", "system"));
    for attr in ["create_subprocess_exec", "create_subprocess_shell"] {
        assert!(is_inheriting_call("asyncio", attr), "{attr}");
    }
    assert!(!is_inheriting_call("subprocess", "check_stdin"));
    assert!(!is_inheriting_call("sys", "run"));
}

#[test]
fn missing_stdin_is_flagged_with_line_and_snippet() {
    let found = find_subprocess_calls("import subprocess\nsubprocess.run(['ls'])\n", "x.py");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].file, "x.py");
    assert_eq!(found[0].line, 2);
    assert_eq!(found[0].snippet, "subprocess.run(['ls'])");
}

#[test]
fn explicit_stdin_and_input_are_safe() {
    for src in [
        "import subprocess\nsubprocess.run(['ls'], stdin=subprocess.DEVNULL)\n",
        "import subprocess\nsubprocess.run(['ls'], input=b'data')\n",
        "import subprocess\nsubprocess.Popen(['ls'], stdin=subprocess.DEVNULL)\n",
    ] {
        assert!(find_subprocess_calls(src, "x.py").is_empty(), "{src}");
    }
}

#[test]
fn inline_noqa_marker_exempts_a_call() {
    let flagged = find_subprocess_calls("import subprocess\nsubprocess.run(['ls'])\n", "x.py");
    assert_eq!(flagged.len(), 1);
    let exempt = find_subprocess_calls(
        "import subprocess\nsubprocess.run(['ls'])  # noqa: subprocess-stdin\n",
        "x.py",
    );
    assert!(exempt.is_empty());
}

#[test]
fn splatted_kwargs_helper_counts_only_when_it_sets_stdin() {
    let safe_const = "import subprocess\n_KW = dict(capture_output=True, stdin=subprocess.DEVNULL)\nsubprocess.run(['ls'], **_KW)\n";
    assert!(find_subprocess_calls(safe_const, "x.py").is_empty());
    let safe_fn = "import subprocess\ndef _kw(timeout):\n    return dict(timeout=timeout, stdin=subprocess.DEVNULL)\nsubprocess.run(['ls'], **_kw(3))\n";
    assert!(find_subprocess_calls(safe_fn, "x.py").is_empty());
    let unsafe_const = "import subprocess\n_KW = dict(capture_output=True, text=True)\nsubprocess.run(['ls'], **_KW)\n";
    assert_eq!(find_subprocess_calls(unsafe_const, "x.py").len(), 1);
    let undefined = "import subprocess\nsubprocess.run(['ls'], **_KW)\n";
    assert_eq!(find_subprocess_calls(undefined, "x.py").len(), 1);
    // A later unrelated call passing stdin= must not vouch for the splat.
    let unrelated = "import subprocess\nkwargs = {'capture_output': True}\nsubprocess.run(['child'], **kwargs)\nsubprocess.run(['other'], stdin=subprocess.DEVNULL)\n";
    let found = find_subprocess_calls(unrelated, "x.py");
    assert_eq!(found.iter().map(|v| v.line).collect::<Vec<_>>(), vec![3]);
}

#[test]
fn call_with_arguments_on_the_next_line_is_checked() {
    let multiline = "import subprocess\nsubprocess.run(\n    ['ffmpeg', '-y'],\n    check=True,\n)\n";
    let found = find_subprocess_calls(multiline, "x.py");
    assert_eq!(found.iter().map(|v| v.line).collect::<Vec<_>>(), vec![2]);
    let fixed = multiline.replace("check=True,", "stdin=subprocess.DEVNULL, check=True,");
    assert!(find_subprocess_calls(&fixed, "x.py").is_empty());
}

#[test]
fn other_inheriting_apis_and_mention_shapes() {
    let os_call = find_subprocess_calls("import os\nos.system('ls')\n", "x.py");
    assert_eq!(os_call.iter().map(|v| v.line).collect::<Vec<_>>(), vec![2]);
    let aio = find_subprocess_calls(
        "import asyncio\nasyncio.create_subprocess_shell('ls')\n",
        "x.py",
    );
    assert_eq!(aio.iter().map(|v| v.line).collect::<Vec<_>>(), vec![2]);
    // `x.subprocess.run(...)` matches via the inner owner, like upstream.
    let dotted = find_subprocess_calls("import subprocess\nmod.subprocess.run(['ls'])\n", "x.py");
    assert_eq!(dotted.iter().map(|v| v.line).collect::<Vec<_>>(), vec![2]);
    // Mentions in comments and string literals are not calls.
    let mentions = "import subprocess\n# subprocess.run(['ls'])\nreminder = \"subprocess.run(['x'])\"\n";
    assert!(find_subprocess_calls(mentions, "x.py").is_empty());
}

#[test]
fn path_helpers_match_upstream_policy() {
    assert!(is_known_safe("agent/shell_hooks.py"));
    assert!(is_known_safe("plugins/security-guidance/patterns.py"));
    assert!(is_known_safe("plugins\\security-guidance\\patterns.py"));
    assert!(!is_known_safe("agent/other.py"));
    assert!(relative_has_skip_dir("some/dir/tests/foo.py"));
    assert!(!relative_has_skip_dir("some/dir/src/foo.py"));
    assert!(is_plugin_test_file("/home/u/.hermes/plugins/x/conftest.py"));
    assert!(is_plugin_test_file("/home/u/.hermes/plugins/x/tests/a.py"));
    assert!(!is_plugin_test_file("/home/u/.hermes/plugins/x/hooks.py"));
}
