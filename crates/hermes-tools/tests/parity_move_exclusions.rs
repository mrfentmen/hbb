//! Parity tests for `scripts/move/exclusions.py` @ a6d60ed.
//!
//! Upstream has no dedicated test file; these oracles are derived line by
//! line from the module itself (docstring contract, reason strings,
//! `EXCLUDED`/`BY_HAND` rows, and `anchor_spans` semantics). No executable
//! check is run by the agent: `cargo test` is deferred to CI.

#[path = "../src/move_exclusions.rs"]
mod move_exclusions;

use move_exclusions::{
    BY_HAND, EXCLUDED, FROZEN, IDENTITY, KEPT_NAMES, LEGACY_CHECKOUT, OLD_NAMES, PERSISTED, SHIPPED,
    TORN_UPDATE, anchor_spans,
};

#[test]
fn reason_strings_are_exact() {
    assert_eq!(SHIPPED, "called by shipped updaters and installers of earlier releases");
    assert_eq!(
        PERSISTED,
        "text persisted into units, launchers, desktop entries and the Codex MCP config that outlive this tree"
    );
    assert_eq!(IDENTITY, "matches processes started before the move by their old command line");
    assert_eq!(FROZEN, "frozen code for historical updaters");
    assert_eq!(
        TORN_UPDATE,
        "torn-update fallback that reads the directory a killed update moved aside"
    );
    assert_eq!(OLD_NAMES, "a test of how old top-level names resolve, so it names them on purpose");
    assert_eq!(
        LEGACY_CHECKOUT,
        "run with a checkout from before the move on PYTHONPATH, so it imports that checkout's names"
    );
}

#[test]
fn kept_names_are_shipped_persisted_identity_in_order() {
    assert_eq!(KEPT_NAMES, [SHIPPED, PERSISTED, IDENTITY]);
}

#[test]
fn excluded_has_74_rows_in_upstream_order() {
    assert_eq!(EXCLUDED.len(), 74);
    assert_eq!(EXCLUDED[0], ("hermes_cli/_old_updater.py", "", FROZEN));
    assert_eq!(EXCLUDED[1], ("tests/compat/old_updater_dependencies.py", "", FROZEN));
    assert_eq!(EXCLUDED[2], ("tests/gateway/fixtures/legacy_bot_mailbox.py", "", LEGACY_CHECKOUT));
    assert_eq!(EXCLUDED[3], ("hermes_cli/_launchers.py", "def runtime_command(", PERSISTED));
    assert_eq!(EXCLUDED[73], ("scripts/build/launcher_wrapper.py", "importlib.import_module(\"hermes_bootstrap\")", PERSISTED));
}

#[test]
fn excluded_empty_anchors_are_whole_file_markers() {
    let empties: Vec<&&(&str, &str, &str)> = EXCLUDED.iter().filter(|row| row.1.is_empty()).collect();
    assert_eq!(empties.len(), 3);
    assert!(empties.iter().all(|row| row.2 == FROZEN || row.2 == LEGACY_CHECKOUT));
}

#[test]
fn excluded_covers_all_reasons() {
    let reasons: Vec<&&str> = EXCLUDED.iter().map(|row| &row.2).collect();
    for reason in [SHIPPED, PERSISTED, IDENTITY, FROZEN, TORN_UPDATE, OLD_NAMES, LEGACY_CHECKOUT] {
        assert!(reasons.contains(&&reason), "missing reason {reason:?}");
    }
}

#[test]
fn excluded_escapes_are_evaluated_values() {
    // `'_CLOSURE_REPAIR = """\\'` in Python source is a single trailing backslash.
    let closure = EXCLUDED.iter().find(|row| row.1.starts_with("_CLOSURE_REPAIR")).expect("closure row");
    assert_eq!(closure.1, "_CLOSURE_REPAIR = \"\"\"\\");
    // Multiline anchor carries a real newline, not backslash-n.
    let repair = EXCLUDED
        .iter()
        .find(|row| row.1.starts_with("return ("))
        .expect("repair row");
    assert_eq!(repair.1, "return (\n        # The repair's own stdlib");
    // Persisted `\n` sequences are literal backslash-n, not newlines.
    let early = EXCLUDED
        .iter()
        .find(|row| row.1.contains("_early_recovery"))
        .expect("early recovery row");
    assert_eq!(early.1, "\"        from hermes_cli import _early_recovery\\n\"");
    // Double braces survive (no f-string evaluation in the anchor table).
    let ssh = EXCLUDED
        .iter()
        .find(|row| row.0 == "hermes_cli/gateway_connections_ssh_remote.py")
        .expect("ssh row");
    assert_eq!(ssh.1, "raw=open(f\"/proc/{{pid}}/cmdline\",\"rb\").read()");
    // Bootstrap program anchor carries real newlines.
    let boot = EXCLUDED
        .iter()
        .find(|row| row.0 == "tests/test_hermes_bootstrap.py")
        .expect("bootstrap row");
    assert_eq!(
        boot.1,
        "program = r\"\"\"\nimport importlib.util, os, sys\nfrom importlib.abc import MetaPathFinder"
    );
}

#[test]
fn excluded_spot_checks_match_upstream() {
    assert!(EXCLUDED.contains(&(
        "hermes_cli/_launchers.py",
        "command = ([str(root / \".hermes/bin/hermes\"), \"--run-module\", \"run_agent\"]",
        PERSISTED
    )));
    assert!(EXCLUDED.contains(&(
        "hermes_cli/codex_runtime_plugin_migration.py",
        "\"args\": [\"-P\", \"-m\", \"agent.transports.hermes_tools_mcp_server\"],",
        PERSISTED
    )));
    assert!(EXCLUDED.contains(&(
        "hermes_cli/gateway.py",
        "_LEGACY_UNIT_EXECSTART_MARKERS: tuple[str, ...] = (",
        IDENTITY
    )));
    assert!(EXCLUDED.contains(&(
        "scripts/desktop-update/posix.sh",
        "UPDATE_INVOKE=(\"$bin/python\" -m hermes_cli.main)",
        SHIPPED
    )));
    assert!(EXCLUDED.contains(&(
        "tests/hermes_cli/test_stale_root_module_bridge.py",
        "def pre_handoff_purge(",
        OLD_NAMES
    )));
    assert!(EXCLUDED.contains(&("gateway/status.py", "def profile_flag_value(", IDENTITY)));
}

#[test]
fn by_hand_has_12_rows_in_upstream_order() {
    assert_eq!(BY_HAND.len(), 12);
    assert_eq!(
        BY_HAND[0],
        (
            "cron/lifecycle_guard.py",
            "r\"|(?:\\b(?:p?kill|taskkill|stop-process)\\b[^\\n]*\\bhermes\\b[^\\n]*\\bgateway)\""
        )
    );
    assert_eq!(BY_HAND[2], ("gateway/status.py", "def _gateway_command_subcommand("));
    assert_eq!(
        BY_HAND[11],
        (
            "tools/skill_lock.py",
            "if verb == \"hermes\" or (verb.startswith(\"python\") and \"hermes_cli.main\" in args):"
        )
    );
}

#[test]
fn by_hand_regex_escapes_are_single_backslashes() {
    assert_eq!(
        BY_HAND[1].1,
        "_GATEWAY_CMDLINE_TOKEN_RE = re.compile(r\"(?i)hermes_cli|\\bhermes\\b[^\\n]*\\bgateway\\b|\\bgateway\\b[^\\n]*\\bhermes\\b\")"
    );
    assert_eq!(
        BY_HAND[4].1,
        "r\"\\s*from\\s+(?P<target>hermes_cli\\.main)\\s+import\\s+main\\s*;\\s*sys\\.exit\\(\\s*main\\(\\)\\s*\\)\")),"
    );
}

#[test]
fn anchor_spans_empty_anchor_is_whole_file() {
    assert_eq!(anchor_spans("", ""), vec![(1, 1)]);
    assert_eq!(anchor_spans("x", ""), vec![(1, 1)]);
    assert_eq!(anchor_spans("a\nb\n", ""), vec![(1, 3)]);
    assert_eq!(anchor_spans("a\nb", ""), vec![(1, 2)]);
}

#[test]
fn anchor_spans_missing_anchor_is_empty() {
    assert_eq!(anchor_spans("x = 1\n", "zzz"), Vec::<(usize, usize)>::new());
}

#[test]
fn anchor_spans_single_non_statement_site() {
    assert_eq!(anchor_spans("print('hi')\n", "hi"), vec![(1, 1)]);
}

#[test]
fn anchor_spans_widens_def_to_body_end() {
    let source = "def foo():\n    x = 1\n    return x\n";
    assert_eq!(anchor_spans(source, "def foo():"), vec![(1, 3)]);
}

#[test]
fn anchor_spans_widens_class_to_body_end() {
    let source = "class A:\n    x = 1\n    def m(self):\n        return 1\n";
    assert_eq!(anchor_spans(source, "class A:"), vec![(1, 4)]);
}

#[test]
fn anchor_spans_widens_assignment_logical_line() {
    let source = "x = (\n    1 +\n    2\n)\n";
    assert_eq!(anchor_spans(source, "x = ("), vec![(1, 4)]);
}

#[test]
fn anchor_spans_widens_triple_quote_assignment() {
    let source = "_CLOSURE_REPAIR = \"\"\"\\\nline2\n\"\"\"\n";
    assert_eq!(anchor_spans(source, "_CLOSURE_REPAIR = \"\"\"\\"), vec![(1, 3)]);
}

#[test]
fn anchor_spans_widens_return_logical_line() {
    let source = "def f():\n    return (\n        1\n    )\n";
    assert_eq!(anchor_spans(source, "return ("), vec![(2, 4)]);
}

#[test]
fn anchor_spans_reports_every_occurrence() {
    assert_eq!(anchor_spans("x = 1\nx = 1\n", "x = 1"), vec![(1, 1), (2, 2)]);
}

#[test]
fn anchor_spans_overlapping_matches_advance_by_one() {
    assert_eq!(anchor_spans("aaa", "aa"), vec![(1, 1), (1, 1)]);
}

#[test]
fn anchor_spans_multiline_anchor_without_statement() {
    let source = "first\nreturn (\n        # The repair's own stdlib\n";
    assert_eq!(
        anchor_spans(source, "return (\n        # The repair's own stdlib"),
        vec![(2, 3)]
    );
}

#[test]
fn anchor_spans_syntax_error_has_no_widening() {
    assert_eq!(anchor_spans("def broken(:\n", "def broken(:"), vec![(1, 1)]);
}

#[test]
fn anchor_spans_module_level_multiline_return_does_not_widen() {
    // `return` outside a function is a SyntaxError upstream (`tree = None`),
    // so the site stays on its first line instead of widening to line 3.
    let source = "return (\n    1\n)\n";
    assert_eq!(anchor_spans(source, "return ("), vec![(1, 1)]);
}

#[test]
fn anchor_spans_finds_anchor_after_multibyte_text() {
    let source = "é\ndef foo():\n    pass\n";
    assert_eq!(anchor_spans(source, "def foo():"), vec![(2, 3)]);
}

#[test]
fn anchor_spans_async_def_column_points_at_def() {
    // Upstream `col_offset` for `async def` is the `def` keyword: widening
    // only applies when the anchor starts exactly at `def`.
    let source = "async def foo():\n    return 1\n";
    assert_eq!(anchor_spans(source, "async def foo():"), vec![(1, 1)]);
    assert_eq!(anchor_spans(source, "def foo():"), vec![(1, 2)]);
}
