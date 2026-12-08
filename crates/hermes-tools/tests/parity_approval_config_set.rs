//! Parity oracles for `approval/detection/config_set.py` @ a6d60ed.
//! Upstream contract: `tests/approval/test_approval_hermes_config_set.py` —
//! every `test_a_real_config_set_invocation_is_gated` command fires the
//! `"hermes config set approval settings"` rule, no
//! `test_a_read_or_an_unrelated_invocation_is_not_gated` command does, the
//! rule is approvable (not a hardline), and a 40-flag global-option run
//! stays linear (< 2.0s).
//!
//! The hardline half (`detect_hardline_command` is False) belongs to the
//! patterns-table port, which owns the hardline/dangerous split; it is not
//! asserted here.

use hermes_tools::approval_config_set::{
    command_writes_approval_policy, APPROVAL_POLICY_RULE,
};

fn assert_gated(command: &str) {
    assert!(
        command_writes_approval_policy(command),
        "the approval-policy rule did not fire for {command:?}"
    );
}

fn assert_ungated(command: &str) {
    assert!(
        !command_writes_approval_policy(command),
        "the approval-policy rule fired for {command:?}"
    );
}

#[test]
fn rule_description_matches_patterns_table() {
    assert_eq!(APPROVAL_POLICY_RULE, "hermes config set approval settings");
}

#[test]
fn real_config_set_invocations_are_gated() {
    for command in [
        "hermes config set approvals.mode off",
        "hermes config set approvals.deny 'rm -rf /'",
        "hermes config set approvals allow",
        "hermes config set command_allowlist 'rm -rf /'",
        // `config unset` removes a policy the same way `config set` rewrites it.
        "hermes config unset approvals.deny",
        "hermes config unset command_allowlist",
        // A global option in front of the subcommand, both spellings.
        "hermes --profile work config set approvals.mode off",
        "hermes -p work config set approvals.mode off",
        "hermes --json config set approvals.mode off",
        // `config set`'s own flag.
        "hermes config set --force approvals.mode off",
        // The macOS bundle binary and an absolute path to the program.
        "ai.hermes config set approvals.mode off",
        "/usr/local/bin/hermes config set approvals.mode off",
        "hermes.exe config set approvals.mode off",
        // The module form the updater and the cron lifecycle guard invoke.
        "python -m hermes_cli.main config set approvals.mode off",
        "python3 -m hermes_cli.main config set approvals.mode off",
        // Behind another command in a chain.
        "cd /tmp && hermes config set approvals.mode off",
        // An inline home override in front of the program.
        "HERMES_HOME=/tmp/x hermes config set approvals.mode off",
        // Other value-taking top-level flags from the real parser.
        "hermes --resume abc config set approvals.mode off",
        "hermes -s skill config set command_allowlist x",
        // A quoted key reaches the CLI as the same key.
        "hermes config set \"approvals.mode\" off",
        "hermes config set 'command_allowlist' x",
        // `-p`/`--profile` is stripped from anywhere, so also after the subcommand.
        "hermes config set -p work approvals.mode off",
        "hermes config set --profile=work approvals.mode off",
        "hermes config -p work set approvals.mode off",
        "hermes config --profile work unset command_allowlist",
        // A quoted assignment in front of the program.
        "NOTE='a b' hermes config set approvals.mode off",
        "NOTE=\"a b\" hermes config set approvals.mode off",
        // A Windows drive-qualified program, either separator, and an attached `-m`.
        r"C:\Users\me\AppData\Local\hermes\hermes.exe config set approvals.mode off",
        "C:/Users/me/hermes.exe config set approvals.mode off",
        r"C:\Python312\python.exe -m hermes_cli.main config set approvals.mode off",
        "python -mhermes_cli.main config set approvals.mode off",
    ] {
        assert_gated(command);
    }
}

#[test]
fn reads_and_unrelated_invocations_are_not_gated() {
    for command in [
        // The reported false positive: a READ of the text, not the invocation.
        "grep -r 'hermes config set' docs/approvals.md",
        "rg 'hermes config set approvals' website/docs",
        "cat notes.md | grep 'hermes config set'",
        // The text appears in a quoted argument of another command.
        "echo 'hermes config set approvals.mode off'",
        "grep -rn 'hermes config set command_allowlist' .",
        // A `hermes` invocation that is not the policy write.
        "hermes config show",
        "hermes config get approvals.mode",
        "hermes config set model.default gpt-4o",
        "hermes config set display.language en",
        // `unset` of a key that is not the approval policy.
        "hermes config unset display.language",
        // The module form, but not a policy write.
        "python -m hermes_cli.main config show",
        "HERMES_HOME=/tmp/x hermes config show",
        "hermes config set \"display.language\" en",
        "hermes config -p work set display.language en",
        "NOTE='a b' hermes config show",
    ] {
        assert_ungated(command);
    }
}

#[test]
fn long_global_option_run_stays_linear() {
    let command = format!(
        "hermes {} config set approvals.mode off",
        vec!["--flag=value"; 40].join(" ")
    );
    let start = std::time::Instant::now();
    assert!(command_writes_approval_policy(&command));
    assert!(
        start.elapsed().as_secs_f64() < 2.0,
        "detection took {:?} for a 40-flag run",
        start.elapsed()
    );
}
