//! Parity oracles for `approval/floors.py` — pre-gate floors.
//!
//! Mirrors upstream `tests/approval/test_allowlist_quoted_metachars.py`,
//! `tests/approval/test_approval_deny_rules.py` (deny subset owned by the
//! floors projection) and `tests/tools/test_blocked_command_guidance.py`
//! (parser-limit recovery) @ `a6d60ed`. Covers the quote-aware allowlist
//! operator, user-deny matching with quote obfuscation, permanent-allowlist
//! exact/glob matching, and hardline recovery guidance with payload saving.
//!
//! Deferred to the detection crate (documented in `approval_floors`): full
//! heredoc/payload recursion and resolved-home folding. These tests pin only
//! the floors-owned projection, with full-strength assertions on every
//! covered case.

use std::fs;
use std::time::{Duration, UNIX_EPOCH};

use hermes_tools::approval_floors::{
    command_matches_permanent_allowlist, deny_command_variants, expand_ansi_c_quotes,
    hardline_block_result, hardline_block_result_with_save, has_allowlist_shell_operator,
    matching_permanent_allowlist_entry, match_user_deny_rule, save_blocked_payload,
    sudo_stdin_block_result, user_deny_block_result, FALLBACK_MATCH_SUFFIX,
    MALFORMED_EXEC_DESCRIPTION, PARSER_LIMIT_DESCRIPTION,
};

fn deny(pats: &[&str]) -> Vec<String> {
    pats.iter().map(|s| s.to_string()).collect()
}

// ── has_allowlist_shell_operator: simple stays simple ────────────────────

#[test]
fn plain_command_is_simple() {
    assert!(!has_allowlist_shell_operator("git status"));
}

#[test]
fn quoted_metacharacters_are_literal() {
    let cmd = "cargo bench --manifest-path layers/layer3/Cargo.toml --bench standardized_criterion -- '^layer3/write/file-wal/batch-(10|1000|10000)$'";
    assert!(!has_allowlist_shell_operator(cmd));
}

#[test]
fn double_quoted_literal_metachars() {
    assert!(!has_allowlist_shell_operator(r#"grep -r "a|b;c" src"#));
}

#[test]
fn escaped_metachar_is_literal() {
    assert!(!has_allowlist_shell_operator("grep foo\\;bar file.txt"));
}

#[test]
fn unquoted_dollar_variable_is_simple() {
    assert!(!has_allowlist_shell_operator("echo $HOME"));
}

#[test]
fn unquoted_parens_alone_are_not_compound() {
    assert!(!has_allowlist_shell_operator("pytest -k (a and b)"));
}

// ── genuinely compound ───────────────────────────────────────────────────

#[test]
fn unquoted_operators_are_compound() {
    for cmd in [
        "git status; rm -rf /tmp/x",
        "git status && make",
        "git status || make",
        "cat foo | grep bar",
        "echo hi > /etc/passwd",
        "cat < seed",
        "echo `rm x`",
        "echo $(rm x)",
        "git status\nrm x",
        "git status & disown",
    ] {
        assert!(has_allowlist_shell_operator(cmd), "{cmd}");
    }
}

#[test]
fn dollar_inside_double_quotes_is_active() {
    assert!(has_allowlist_shell_operator(r#"echo "$(rm x)""#));
    assert!(has_allowlist_shell_operator("echo \"`rm x`\""));
    assert!(has_allowlist_shell_operator(r#"echo "$HOME""#));
}

#[test]
fn unterminated_quote_is_compound() {
    assert!(has_allowlist_shell_operator("echo 'unterminated"));
}

#[test]
fn quoted_payload_with_interpreter_option() {
    for cmd in [
        "sh -c 'rm -rf /tmp/x; echo done'",
        "bash -c \"make | tee log\"",
        "git -c alias.x='!touch /tmp/pwn; printf ok' x",
        "node --eval 'require(\"child_process\").exec(\"id\")>1'",
        "perl -e 'system(\"id\");'",
    ] {
        assert!(has_allowlist_shell_operator(cmd), "{cmd}");
    }
}

#[test]
fn interpreter_option_without_quoted_metachars() {
    assert!(has_allowlist_shell_operator("python -c 'print(1)'"));
    assert!(!has_allowlist_shell_operator("python -c 'import sys'"));
}

// ── subscript builtins ───────────────────────────────────────────────────

#[test]
fn quoted_substitution_in_evaluated_operand_is_compound() {
    let sub = ["test -v 'a[$(id)]'", "[ -v 'a[$(id)]' ]", "[[ -v 'a[$(id)]' ]]"];
    for cmd in sub {
        assert!(has_allowlist_shell_operator(cmd), "{cmd}");
    }
    assert!(has_allowlist_shell_operator("unset 'a[$(id)]'"));
    assert!(has_allowlist_shell_operator("printf -v 'a[$(id)]' x"));
}

#[test]
fn literal_operands_stay_simple() {
    for cmd in [
        "test -f foo",
        "test -v SHELL",
        "test -v 'a[x]'",
        "printf '%s' '$(id)'",
        "cargo bench -- '^a(b|c)$'",
    ] {
        assert!(!has_allowlist_shell_operator(cmd), "{cmd}");
    }
}

// ── permanent allowlist ──────────────────────────────────────────────────

#[test]
fn cargo_glob_matches_quoted_regex_filter() {
    let pats = deny(&["cargo *"]);
    let cmd = "cargo bench --bench standardized_criterion -- '^layer3/write/file-wal/batch-(10|1000|10000)$'";
    assert!(command_matches_permanent_allowlist(cmd, &pats));
    assert_eq!(
        matching_permanent_allowlist_entry(cmd, &pats).as_deref(),
        Some("cargo *")
    );
}

#[test]
fn glob_still_refuses_compound() {
    let pats = deny(&["cargo *"]);
    assert!(!command_matches_permanent_allowlist(
        "cargo build && rm -rf /tmp/x",
        &pats
    ));
}

#[test]
fn glob_refuses_git_alias_payload() {
    let pats = deny(&["git *"]);
    assert!(!command_matches_permanent_allowlist(
        "git -c alias.x='!touch /tmp/pwn; printf ok' x",
        &pats
    ));
}

#[test]
fn exact_match_and_empty_command() {
    let pats = deny(&["git status"]);
    assert!(command_matches_permanent_allowlist("git status", &pats));
    assert!(!command_matches_permanent_allowlist("", &pats));
    assert!(!command_matches_permanent_allowlist("   ", &pats));
}

// ── user deny rules ──────────────────────────────────────────────────────

#[test]
fn no_config_is_noop() {
    assert_eq!(match_user_deny_rule("git push --force origin main", &[]), None);
}

#[test]
fn quote_obfuscation_still_matches() {
    let pats = deny(&["git push --force*"]);
    assert!(match_user_deny_rule("git pu\"\"sh --force origin main", &pats).is_some());
}

#[test]
fn whole_quoted_argument_matches_after_quote_removal() {
    let pats = deny(&["git status", "rm -rf /important*"]);
    for cmd in [
        "git \"status\"",
        "git 'status'",
        "git \\status",
        "rm -rf \"/important/data\"",
    ] {
        assert!(match_user_deny_rule(cmd, &pats).is_some(), "{cmd}");
    }
    assert_eq!(match_user_deny_rule("git \"sta tus\"", &pats), None);
}

#[test]
fn backslash_inside_double_quotes_stays_data() {
    let pats = deny(&["git status"]);
    assert_eq!(match_user_deny_rule("git \"st\\atus\"", &pats), None);
}

#[test]
fn deny_is_case_insensitive() {
    let pats = deny(&["GIT STATUS"]);
    assert_eq!(
        match_user_deny_rule("git status", &pats).as_deref(),
        Some("GIT STATUS")
    );
}

#[test]
fn deny_variants_cover_wrapper_peeling() {
    let pats = deny(&["sudo *"]);
    assert!(match_user_deny_rule("sudo -n id -u", &pats).is_some());
    assert!(match_user_deny_rule("/usr/bin/sudo -n id -u", &pats).is_some());
    assert!(match_user_deny_rule("env sudo -n id -u", &pats).is_some());
    assert!(match_user_deny_rule("/opt/bin/sudo -n id -u", &[]).is_none());
}

#[test]
fn deny_projection_keeps_path_rules() {
    let pats = deny(&["/usr/bin/sudo -n id -u"]);
    assert!(match_user_deny_rule("env /usr/bin/sudo -n id -u; true", &pats).is_some());
    assert_eq!(
        match_user_deny_rule("/opt/bin/sudo -n id -u", &pats),
        None
    );
}

#[test]
fn user_deny_block_message_names_rule() {
    let r = user_deny_block_result("git push --force*");
    assert!(!r.approved);
    assert!(r.user_deny);
    assert!(!r.hardline);
    assert!(r.message.contains("approvals.deny"));
    assert!(r.message.contains("git push --force*"));
    assert!(r.message.contains("--yolo"));
}

#[test]
fn sudo_stdin_block_names_vector() {
    let r = sudo_stdin_block_result("sudo reads a password from stdin");
    assert!(!r.approved);
    assert!(r.message.contains("sudo -S"));
    assert!(r.message.contains("brute-force"));
}

// ── ANSI-C expansion ─────────────────────────────────────────────────────

#[test]
fn ansi_c_hex_decodes_to_real_word() {
    assert_eq!(
        expand_ansi_c_quotes("$'\\x72\\x6d' -rf /"),
        "'rm' -rf /"
    );
}

#[test]
fn ansi_c_plain_passthrough() {
    assert_eq!(expand_ansi_c_quotes("git status"), "git status");
}

// ── hardline recovery ────────────────────────────────────────────────────

#[test]
fn parser_limit_block_saves_payload_and_names_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path();
    let cmd = "python3 -c 'x = 1; '";
    let r = hardline_block_result_with_save(PARSER_LIMIT_DESCRIPTION, cmd, home, true);
    assert!(!r.approved);
    assert!(r.hardline);
    assert!(r.message.contains("RECOVERY"));
    assert!(r.message.contains("blocked-scripts"));
    assert!(r.message.contains("smaller commands"));
    assert!(r.message.contains("Do not run the payload from a file"));
    let saved = save_marker(&r.message);
    let body = fs::read_to_string(&saved).expect("saved payload");
    assert!(body.starts_with("#!/usr/bin/env bash"));
    assert!(body.contains(cmd));
    assert!(!r.message.contains(&format!("bash {saved}")));
}

#[test]
fn save_failure_still_gives_recovery_steps() {
    let r = hardline_block_result(PARSER_LIMIT_DESCRIPTION, "python3 -c 'x'", None);
    assert!(r.message.contains("RECOVERY"));
    assert!(r.message.contains("smaller commands"));
    assert!(!r.message.contains("bash /path/script.sh"));
}

#[test]
fn malformed_and_fallback_descriptions_recover() {
    for desc in [
        MALFORMED_EXEC_DESCRIPTION,
        &format!("some rule{FALLBACK_MATCH_SUFFIX}"),
    ] {
        let r = hardline_block_result(desc, "cmd", None);
        assert!(r.message.contains("RECOVERY"), "{desc}");
    }
}

#[test]
fn real_hardline_blocks_unchanged() {
    let dir = tempfile::tempdir().expect("tempdir");
    let r = hardline_block_result_with_save(
        "recursive delete of root filesystem",
        "rm -rf --no-preserve-root /",
        dir.path(),
        true,
    );
    assert!(!r.message.contains("RECOVERY"));
    assert!(r.message.contains("unconditional blocklist"));
    assert!(
        !dir.path().join("cache").join("blocked-scripts").exists(),
        "nothing saved for a genuine hardline block"
    );
}

#[test]
fn save_disabled_returns_none() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_eq!(
        save_blocked_payload("echo hi", dir.path(), false),
        None
    );
}

#[test]
fn old_saved_payloads_cleaned() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path();
    let script_dir = home.join("cache").join("blocked-scripts");
    fs::create_dir_all(&script_dir).expect("mkdir");
    let stale = script_dir.join("blocked-1-dead.sh");
    fs::write(&stale, "old").expect("write");
    let f = fs::File::options().write(true).open(&stale).expect("open");
    f.set_modified(UNIX_EPOCH + Duration::from_secs(1))
        .expect("set mtime");
    drop(f);
    hardline_block_result_with_save(PARSER_LIMIT_DESCRIPTION, "python3 -c 'y'", home, true);
    assert!(!stale.exists(), "stale payload must be cleaned");
}

#[test]
fn deny_variants_include_normalized_and_executable_forms() {
    let variants = deny_command_variants("git \"status\"");
    assert!(variants.contains(&"git \"status\"".to_string()));
    assert!(variants.iter().any(|v| v == "git status"));
}

fn save_marker(message: &str) -> String {
    let marker = "saved to ";
    let start = message.find(marker).expect("saved path") + marker.len();
    let rest = &message[start..];
    let end = rest
        .find(" for the user")
        .expect("saved path end");
    rest[..end].to_string()
}
