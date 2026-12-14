//! Parity tests for approval/detection/sudo_stdin.py @ a6d60ed (186 LOC).
//!
//! Mirrors the pure/command-shape half of the upstream guard: the description
//! text, the fast prefilter, the sudo option walk, and the top-level
//! `(is_blocked, description)` verdict with and without a configured
//! `SUDO_PASSWORD`. Live profile-scope reads and parser-budget paths are
//! deferred to CI: the scope seam is covered by the explicit password flag and
//! the scan is linear, so there is no budget to trip.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_tools::sudo_stdin::{
    check_sudo_stdin_guard, check_sudo_stdin_guard_with_password, may_request_sudo_stdin,
    sudo_requests_stdin, SUDO_STDIN_DESCRIPTION,
};

const BLOCKED: Option<&str> = Some(SUDO_STDIN_DESCRIPTION);

#[test]
fn description_matches_upstream_text() {
    assert_eq!(SUDO_STDIN_DESCRIPTION, "sudo password guessing via stdin (sudo -S/--stdin)");
}

#[test]
fn prefilter_only_passes_sudo_with_a_stdin_hint_or_an_expansion() {
    let cases: &[(&str, bool)] = &[
        ("sudo -S id", true),
        ("sudo --stdin id", true),
        ("sudo --st id", true),
        ("sudo -ES id", true),
        ("sudo -uS id", true),
        ("sudo id", false),
        ("sudo -A id", false),
        ("sudo -s id", false),
        ("sudo -u root id", false),
        ("echo hi", false),
        ("grep -S file", false),
        ("echo sudo", false),
        ("echo sudo -S", true),
        ("echo $HOME", true),
        ("echo `id`", true),
        ("echo a{b}", true),
        ("SUDO_ID=1 env", false),
    ];
    for (command, expected) in cases {
        assert_eq!(may_request_sudo_stdin(command), *expected, "command: {command:?}");
    }
}

#[test]
fn option_walk_sets_stdin_before_the_command_operand() {
    let cases: &[(&str, bool)] = &[
        ("sudo -S id", true),
        ("sudo -ES id", true),
        ("sudo -S", true),
        ("sudo --stdin id", true),
        ("sudo --st id", true),
        ("sudo --stdin=x id", true),
        ("sudo -p secret -S id", true),
        ("sudo -u root -S id", true),
        ("sudo -C 5 -S id", true),
        ("sudo VAR=1 -S id", true),
        ("sudo 2>/dev/null -S id", true),
        ("sudo > out -S id", true),
        ("sudoedit -S file", true),
        ("/usr/bin/sudo -S id", true),
        ("sudo id", false),
        ("sudo -u S id", false),
        ("sudo -uS id", false),
        ("sudo -pS id", false),
        ("sudo -g A id", false),
        ("sudo -- id", false),
        ("sudo -", false),
        ("sudo --askpass id", false),
        ("sudo -A id", false),
        ("sudo -n id", false),
        ("sudo VAR=1 id", false),
        ("sudo # -S id", false),
    ];
    for (segment, expected) in cases {
        assert_eq!(sudo_requests_stdin(segment), *expected, "segment: {segment:?}");
    }
}

#[test]
fn guard_blocks_unconfigured_sudo_stdin() {
    let blocked = [
        "sudo -S id",
        "sudo --stdin whoami",
        "sudo -ES apt-get update",
        "sudo -u root -S id",
        "sudo 2>/dev/null -S id",
        "sudo -S a; sudo -S b",
        "true && sudo --stdin id",
        "xargs sudo -S id",
        "env FOO=1 sudo -S id",
        "nice -n 5 sudo -S id",
        "sh -c 'sudo -S id'",
        "sudoedit -S file",
        "case x in a) sudo -S id;; esac",
    ];
    for command in blocked {
        assert_eq!(
            check_sudo_stdin_guard_with_password(command, false),
            (true, BLOCKED),
            "command: {command:?}"
        );
    }
}

#[test]
fn guard_passes_commands_without_sudo_stdin() {
    let allowed = [
        "sudo id",
        "sudo -u root whoami",
        "sudo -A id",
        "sudo --askpass id",
        "sudo -l",
        "echo hi",
        "echo sudo -S",
        "grep -S sudo file",
        "sudo # -S id",
        "sh -c 'echo hi'",
    ];
    for command in allowed {
        assert_eq!(
            check_sudo_stdin_guard_with_password(command, false),
            (false, None),
            "command: {command:?}"
        );
    }
}

#[test]
fn guard_stays_off_when_sudo_password_is_configured() {
    let commands = [
        "sudo -S id",
        "sudo --stdin whoami",
        "sh -c 'sudo -S id'",
        "sudo id",
        "echo hi",
    ];
    for command in commands {
        assert_eq!(
            check_sudo_stdin_guard_with_password(command, true),
            (false, None),
            "command: {command:?}"
        );
    }
}

#[test]
fn env_backed_guard_agrees_on_commands_without_sudo_stdin() {
    // These never block, so the verdict is independent of the process
    // environment and safe to assert without mutating it.
    assert_eq!(check_sudo_stdin_guard("sudo id"), (false, None));
    assert_eq!(check_sudo_stdin_guard("echo hi"), (false, None));
}
