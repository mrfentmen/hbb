//! Parity oracles for `terminal_backends/environment_session_env.py` @
//! a6d60ed. Upstream has no dedicated test module: the contract lives in
//! `tests/terminal_backends/test_terminal_pipeline_status.py`,
//! `test_snapshot_session_id_leak.py`,
//! `test_snapshot_multiline_session_env_injection.py` and the callers in
//! `environment.py`, which every helper here feeds. This module is pure string
//! building, so the tests pin the generated shell text and the marker parser
//! directly; no shell or project binary is executed.

#[path = "../src/environment_session_env.rs"]
mod environment_session_env;

use environment_session_env::{
    any_case, can_capture_pipestatus, cd_with_fallback, cwd_fallback_marker, cwd_marker,
    cwd_marker_printf, eval_capturing_pipestatus, export_dump_excluding_session_vars,
    passthrough_save_restore, pipe_marker, pipe_marker_printf, secret_fd_token, secret_gen_token,
    secret_handoff_snippet, secret_restore_lines, secret_restore_token, secret_src_token,
    snapshot_bootstrap_script, split_cwd_marker, wrap_command_script, BootstrapOptions,
    WrapOptions, SNAPSHOT_EXCLUDED_ENV_REGEX, SNAP_TMP, SNAP_TMP_SUFFIX,
};

fn base_opts<'a>(cwd: &'a str, snap: &'a str, marker: &'a str) -> WrapOptions<'a> {
    WrapOptions {
        quoted_cwd: cwd,
        quoted_snap: snap,
        cwd_marker: marker,
        ..WrapOptions::default()
    }
}

#[test]
fn marker_and_token_builders_are_exact() {
    assert_eq!(secret_fd_token("s1"), "__HERMES_SFD_s1__");
    assert_eq!(secret_gen_token("s1"), "__HERMES_SGEN_s1__");
    assert_eq!(secret_src_token("s1"), "__HERMES_SSRC_s1__");
    assert_eq!(secret_restore_token("s1"), "__HERMES_SRST_s1__");
    assert_eq!(cwd_marker("s1"), "__HERMES_CWD_s1__");
    assert_eq!(cwd_fallback_marker("s1"), "__HERMES_CWDFB_s1__");
    assert_eq!(pipe_marker("s1"), "__HERMES_PIPE_s1__");
    assert_eq!(SNAP_TMP_SUFFIX, ".tmp.XXXXXXXXXX");
    assert_eq!(SNAP_TMP, "\"$__hermes_snap_tmp\"");
    assert_eq!(
        SNAPSHOT_EXCLUDED_ENV_REGEX,
        "^declare -x (HERMES_SESSION_|HERMES_UI_SESSION_ID|HERMES_CRON_AUTO_DELIVER_|\
         HERMES_CRON_SESSION|HERMES_DELEGATED_CHILD_CONTEXT|HERMES_RPC_|HERMES_KERNEL_DIR)"
    );
}

#[test]
fn marker_printf_and_pipestatus_snippets_are_exact() {
    assert_eq!(cwd_marker_printf("C"), "printf '\\nC%sC\\n' \"$(pwd -P)\"");
    assert_eq!(pipe_marker_printf("P"), "printf '\\nP%sP\\n' \"${{__hermes_ps[*]-}}\"");
    assert_eq!(
        eval_capturing_pipestatus("false | true"),
        "eval 'false | true\n\n__hermes_rc=$? __hermes_ps=(\"${PIPESTATUS[@]}\"); (exit $__hermes_rc) && :'"
    );
    assert_eq!(
        secret_restore_lines("5"),
        "IFS= builtin read -r -d '' __hermes_d <&5 || :; builtin eval \"${__hermes_d-}\"; builtin unset __hermes_d __hermes_sgen"
    );
}

#[test]
fn pipestatus_capture_is_skipped_only_for_heredoc_and_trailing_backslash() {
    assert!(can_capture_pipestatus("false | true"));
    assert!(can_capture_pipestatus("if false; then echo yes; fi"));
    assert!(!can_capture_pipestatus("cat <<'EOF'\nunterminated heredoc"));
    assert!(!can_capture_pipestatus("echo hi \\"));
}

#[test]
fn cd_with_fallback_refuses_explicit_workdir_and_walks_up_otherwise() {
    assert_eq!(cd_with_fallback("/tmp", ""), "builtin cd -- /tmp || exit 126");
    let script = cd_with_fallback("\"/a b\"", "__HERMES_CWDFB_s__");
    for line in [
        "builtin cd -- \"/a b\" 2>/dev/null || { __hermes_d=\"/a b\"",
        "while [ -n \"$__hermes_d\" ] && ! builtin cd -- \"$__hermes_d\" 2>/dev/null; do",
        "  case $__hermes_d in /*/*|[!/]*/*) __hermes_d=${__hermes_d%/*};; /?*) __hermes_d=/;; *) __hermes_d=;; esac",
        "done",
        "[ -n \"$__hermes_d\" ] || builtin cd -- \"$HOME\" 2>/dev/null || builtin cd / || exit 126",
        "printf '\\n__HERMES_CWDFB_s__%s__HERMES_CWDFB_s__\\n' \"$(pwd -P)\"; }",
    ] {
        assert!(script.lines().any(|actual| actual == line), "missing {line:?}");
    }
}

#[test]
fn any_case_expands_letters_and_bracket_classes() {
    assert_eq!(any_case("TOKEN"), "[Tt][Oo][Kk][Ee][Nn]");
    assert_eq!(any_case("*UR[LI]*"), "*[Uu][Rr][LlIi]*");
    assert_eq!(any_case("*_CLIENT_ID"), "*_[Cc][Ll][Ii][Ee][Nn][Tt]_[Ii][Dd]");
    assert_eq!(any_case("[^_]"), "[^_]");
}

#[test]
fn export_dump_unsets_session_vars_before_exporting() {
    let dump = export_dump_excluding_session_vars("/dev/stdout", &[], "", &[], "");
    assert_eq!(
        dump,
        concat!(
            "{ ( unset ${!HERMES_SESSION_*} ${!HERMES_CRON_AUTO_DELIVER_*} ",
            "AI_AGENT HERMES_AGENT ",
            "HERMES_DELEGATED_CHILD_CONTEXT HERMES_CRON_SESSION ",
            "${!HERMES_RPC_*} HERMES_KERNEL_DIR HERMES_UI_SESSION_ID 2>/dev/null; ",
            "builtin export -n SHELLOPTS BASHOPTS 2>/dev/null; ",
            "export -p; ) || true; } >| /dev/stdout"
        )
    );
    // The old grep -vE filter let multi-line values smuggle continuation lines
    // into the snapshot; unsetting the names first is the contract.
    assert!(dump.find("unset").unwrap() < dump.find("export -p").unwrap());
    assert!(dump.contains("builtin export -n SHELLOPTS BASHOPTS 2>/dev/null;"));
}

#[test]
fn export_dump_quotes_caller_names_and_keeps_atomic_redirect() {
    let dump = export_dump_excluding_session_vars(
        "/dev/stdout",
        &["ZZ_LAST", "bad name", "AA_FIRST", "x'y", ""],
        "",
        &[],
        "",
    );
    assert!(dump.contains(" AA_FIRST ZZ_LAST 'bad name' 'x'\"'\"'y' 2>/dev/null;"));
    assert!(!dump.contains(" ''"));
    assert!(dump.contains(">| /dev/stdout"));
    assert!(!dump.contains("> /dev/stdout"));
}

#[test]
fn export_dump_hands_off_credential_shaped_exports_to_the_fd() {
    let dump = export_dump_excluding_session_vars(
        "/dev/stdout",
        &[],
        "9",
        &["MY_TOKEN", "bad-name", "AAA_KEY"],
        "g7",
    );
    assert!(dump.contains("builtin printf '__hermes_sgen=%s\\n' g7;"));
    assert!(dump.contains(">&9 2>/dev/null || __hermes_bad=1;"));
    assert!(dump.contains("builtin printf '\\0' >&9 2>/dev/null;"));
    assert!(dump.contains("compgen -A export -X '!@("));
    assert!(dump.contains("*[Tt][Oo][Kk][Ee][Nn]*"));
    assert!(dump.contains("[Uu][Rr][LlIi]*"));
    assert!(dump.contains("|AAA_KEY|MY_TOKEN"));
    // Reject malformed names so config can never become shell syntax.
    assert!(!dump.contains("bad-name"));
}

#[test]
fn secret_handoff_snippet_uses_only_builtins_and_fails_closed() {
    let snippet = secret_handoff_snippet("4", &["TOKEN"], "gen");
    let head = "builtin set +e; builtin trap '' PIPE; builtin shopt -s extglob; ";
    let record = "builtin printf '%s=' \"$__hermes_v\" && builtin declare -p \"$__hermes_v\" && builtin printf '\\0'";
    let drop = "builtin export -n \"$__hermes_v\"; builtin unset \"$__hermes_v\" 2>/dev/null; done;";
    let tail = "IFS=$__hermes_ifs; builtin unset __hermes_v __hermes_c __hermes_ifs __hermes_bad; ";
    assert!(snippet.starts_with(head));
    assert!(snippet.contains("IFS=$'\\n'; __hermes_bad=;"));
    assert!(snippet.contains("case \"${!__hermes_v-}\" in *://*:*@*) ;; *) continue ;; esac"));
    assert!(snippet.contains(record));
    assert!(snippet.contains(drop));
    assert!(snippet.ends_with(tail));
}

#[test]
fn bootstrap_is_atomic_mktemp_then_mv_and_filters_functions_by_name() {
    let boot = snapshot_bootstrap_script(&BootstrapOptions {
        quoted_cwd: "/work",
        quoted_snap: "'/snap'",
        snap_tmp_template: "'/snap.XXXXXX'",
        excluded_names: &["FOO"],
        cwd_marker: "__HERMES_CWD_s__",
        ..BootstrapOptions::default()
    });
    let lines: Vec<&str> = boot.lines().collect();
    assert_eq!(lines[0], "umask 077");
    assert_eq!(lines[1], "__hermes_snap_tmp=$(mktemp '/snap.XXXXXX') || exit 1");
    assert_eq!(
        lines[2],
        "{ ( unset ${!HERMES_SESSION_*} ${!HERMES_CRON_AUTO_DELIVER_*} AI_AGENT HERMES_AGENT HERMES_DELEGATED_CHILD_CONTEXT HERMES_CRON_SESSION ${!HERMES_RPC_*} HERMES_KERNEL_DIR HERMES_UI_SESSION_ID FOO 2>/dev/null; builtin export -n SHELLOPTS BASHOPTS 2>/dev/null; export -p; ) || true; } >| \"$__hermes_snap_tmp\""
    );
    assert_eq!(
        lines[3],
        "__hermes_fns=$(declare -F | awk '{print $3}' | grep -vE '^_[^_]') || true"
    );
    assert_eq!(
        lines[4],
        "[ -n \"$__hermes_fns\" ] && declare -f $__hermes_fns >> \"$__hermes_snap_tmp\" 2>/dev/null || true"
    );
    assert_eq!(lines[5], "alias -p >> \"$__hermes_snap_tmp\"");
    assert_eq!(lines[6], "echo 'shopt -s expand_aliases' >> \"$__hermes_snap_tmp\"");
    assert_eq!(lines[7], "echo 'set +e' >> \"$__hermes_snap_tmp\"");
    assert_eq!(lines[8], "echo 'set +u' >> \"$__hermes_snap_tmp\"");
    assert_eq!(lines[9], "mv -f \"$__hermes_snap_tmp\" '/snap' || rm -f \"$__hermes_snap_tmp\"");
    assert_eq!(lines[10], "builtin cd -- /work 2>/dev/null || true");
    assert_eq!(lines[11], "printf '\\n__HERMES_CWD_s__%s__HERMES_CWD_s__\\n' \"$(pwd -P)\"");
    assert_eq!(lines.len(), 12);
    assert!(!boot.contains("$BASHPID"));
    assert!(!boot.contains(".tmp.$$"));
}

#[test]
fn passthrough_save_restore_keeps_values_out_of_the_command() {
    let (save, restore) = passthrough_save_restore(&["FOO"]);
    assert_eq!(
        save,
        vec![
            "_HERMES_RUNTIME_PASSTHROUGH_FOO_PRESENT=${FOO+x}",
            "_HERMES_RUNTIME_PASSTHROUGH_FOO_VALUE=${FOO-}",
        ]
    );
    assert_eq!(
        restore,
        vec![
            "if [ \"${_HERMES_RUNTIME_PASSTHROUGH_FOO_PRESENT}\" = x ]; then export FOO=\"${_HERMES_RUNTIME_PASSTHROUGH_FOO_VALUE}\"; else unset FOO; fi",
            "unset _HERMES_RUNTIME_PASSTHROUGH_FOO_PRESENT _HERMES_RUNTIME_PASSTHROUGH_FOO_VALUE",
        ]
    );
    assert!(passthrough_save_restore(&[]).0.is_empty());
}

#[test]
fn wrapper_without_snapshot_runs_eval_cd_and_marker_only() {
    let script = wrap_command_script(
        "echo hi",
        &base_opts("/tmp", "'/nonexistent'", "__HERMES_CWD_test__"),
    );
    assert_eq!(
        script,
        concat!(
            "export AI_AGENT=\"${AI_AGENT:-hermes-agent}\" HERMES_AGENT=\"${HERMES_AGENT:-true}\"\n",
            "export GIT_PAGER=\"${GIT_PAGER:-cat}\" PAGER=\"${PAGER:-cat}\"\n",
            "builtin cd -- /tmp || exit 126\n",
            "eval 'echo hi'\n",
            "__hermes_ec=$?\n",
            "umask 077\n",
            "printf '\\n__HERMES_CWD_test__%s__HERMES_CWD_test__\\n' \"$(pwd -P)\"\n",
            "exit $__hermes_ec"
        )
    );
}

#[test]
fn wrapper_escapes_single_quotes_in_the_command() {
    let script = wrap_command_script("echo 'hi'", &base_opts("/tmp", "'/snap'", "C"));
    assert!(script.contains("eval 'echo '\\''hi'\\'''"));
}

#[test]
fn wrapper_with_snapshot_sources_then_redumps_atomically() {
    let opts = WrapOptions {
        quoted_cwd: "/tmp",
        quoted_snap: "'/snap'",
        snap_tmp_template: "'/snap.XXXXXX'",
        snapshot_ready: true,
        cwd_marker: "C",
        ..WrapOptions::default()
    };
    let script = wrap_command_script("echo hi", &opts);
    assert!(script.starts_with("source '/snap' >/dev/null 2>&1 || true\n"));
    assert!(script.contains(
        "__hermes_snap_tmp=$(mktemp '/snap.XXXXXX') && { { ( unset ${!HERMES_SESSION_*}"
    ));
    let publish = ">| \"$__hermes_snap_tmp\" && mv -f \"$__hermes_snap_tmp\" '/snap'; }";
    assert!(script.contains(publish));
    assert!(!script.contains("> '/snap'"));
    assert!(!script.contains("$BASHPID"));

    let no_persist = WrapOptions {
        persist_env: false,
        ..opts
    };
    let script = wrap_command_script("echo hi", &no_persist);
    assert!(!script.contains("mktemp"));
    assert!(!script.contains("export -p"));
    assert!(script.contains("printf '\\nC%sC\\n' \"$(pwd -P)\""));
}

#[test]
fn wrapper_uses_seed_snapshots_in_first_existing_wins_order() {
    let opts = WrapOptions {
        quoted_cwd: "/tmp",
        quoted_snap: "'/snap'",
        cwd_marker: "C",
        snapshot_ready: true,
        seed_snaps: &["'/parent1'", "'/parent2'"],
        ..WrapOptions::default()
    };
    let script = wrap_command_script("pwd", &opts);
    assert!(script.contains(
        "for __hermes_s in '/snap' '/parent1' '/parent2'; do if [ -f \"$__hermes_s\" ]; then source \"$__hermes_s\" >/dev/null 2>&1 || true; break; fi; done"
    ));
}

#[test]
fn wrapper_captures_pipestatus_as_side_data() {
    let opts = WrapOptions {
        quoted_cwd: "/tmp",
        cwd_marker: "C",
        pipe_marker: "P",
        ..WrapOptions::default()
    };
    let script = wrap_command_script("false | true", &opts);
    assert!(script.contains("eval 'false | true\n\n__hermes_rc=$?"));
    assert!(script.contains("printf '\\nP%sP\\n' \"${__hermes_ps[*]-}\"\nprintf '\\nC%sC\\n'"));

    let plain = wrap_command_script("false", &opts);
    assert!(plain.contains("eval 'false'\n"));
    assert!(!plain.contains("__hermes_ps="));

    let heredoc = wrap_command_script("cat <<'EOF'\nbody", &opts);
    assert!(!heredoc.contains("__hermes_ps="));
}

#[test]
fn wrapper_restores_passthrough_and_closes_secret_fds() {
    let opts = WrapOptions {
        quoted_cwd: "/tmp",
        quoted_snap: "'/snap'",
        cwd_marker: "C",
        snapshot_ready: true,
        passthrough_names: &["FOO"],
        secret_fd: "9",
        secret_names: &["MY_TOKEN"],
        secret_gen: "g1",
        secret_src: "7",
        secret_restore: "8",
        ..WrapOptions::default()
    };
    let script = wrap_command_script("echo hi", &opts);
    assert!(script.starts_with("_HERMES_RUNTIME_PASSTHROUGH_FOO_PRESENT=${FOO+x}\n"));
    assert!(script.contains("source /dev/fd/7 >/dev/null 2>&1 || true\n"));
    let restore = "builtin eval \"${__hermes_d-}\"; builtin unset __hermes_d __hermes_sgen";
    assert!(script.contains(restore));
    assert!(script.contains("eval 'echo hi' 9>&- 7>&- 8<&-\n"));
    assert!(script.contains("export FOO=\"${_HERMES_RUNTIME_PASSTHROUGH_FOO_VALUE}\""));
    assert!(script.contains("builtin printf '__hermes_sgen=%s\\n' g1;"));
    assert!(!script.contains("builtin unset FOO\n"));
}

#[test]
fn split_cwd_marker_returns_last_pair_and_strips_its_line() {
    let (path, output) = split_cwd_marker("hello\n\nM/home/userM\n", "M").unwrap();
    assert_eq!(path.as_deref(), Some("/home/user"));
    assert_eq!(output, "hello\n");

    let (path, output) = split_cwd_marker("\nM/a b M\n", "M").unwrap();
    assert_eq!(path.as_deref(), Some("/a b "));
    assert_eq!(output, "");

    let (path, output) = split_cwd_marker("\nMM\n", "M").unwrap();
    assert_eq!(path, None);
    assert_eq!(output, "");

    let (path, output) = split_cwd_marker("\nM/aM\nkeep\n\nM/bM\n", "M").unwrap();
    assert_eq!(path.as_deref(), Some("/b"));
    assert!(output.contains("keep"));
}

#[test]
fn split_cwd_marker_needs_a_complete_pair_in_the_search_window() {
    assert!(split_cwd_marker("hello\nM/path\n", "M").is_none());
    assert!(split_cwd_marker("plain output", "M").is_none());
    assert!(split_cwd_marker("text", "").is_none());

    let far = format!("\nM{}M\n", "x".repeat(5_000));
    assert!(split_cwd_marker(&far, "M").is_none());
    let expected = "x".repeat(100);
    let near = format!("\nM{expected}M\n");
    let (path, _) = split_cwd_marker(&near, "M").unwrap();
    assert_eq!(path.as_deref(), Some(expected.as_str()));
}
