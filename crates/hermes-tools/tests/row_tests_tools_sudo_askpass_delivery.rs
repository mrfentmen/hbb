//! Parity oracles for inventory key `tests.tools.test_sudo_askpass_delivery`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_sudo_askpass_delivery.py —
//! askpass prologue shape, timeout-token fill, capability probe script,
//! own-stdin-or-askpass table, sudo-word collection, marker text, background
//! table, and probe caching. Those cases are exercised against the real
//! `hermes_tools::sudo_askpass` helpers, not a fixture-backed success path.
//! Live shell/FIFO delivery, `_prepare_command`/`execute` backend wiring,
//! NOPASSWD/no-password paths, wrong-password judging, and noclobber
//! sessions need a real bash, fake sudo binaries, and the unported terminal
//! backends; deferred to CI.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_tools::sudo_askpass::{
    build_prologue, build_prologue_with, fill_timeout_token, fill_timeout_token_str,
    has_background_sudo, has_own_stdin_or_askpass, sudo_askpass_supported_once, sudo_command_words,
    CAPABILITY_PROBE, SUDO_ASKPASS_PREFIX, SUDO_ASKPASS_SUFFIX, SUDO_ASKPASS_TIMEOUT_TOKEN,
};

const TOKEN: &str = SUDO_ASKPASS_TIMEOUT_TOKEN;
const PRE: &str = SUDO_ASKPASS_PREFIX;
const OPT: &str = SUDO_ASKPASS_SUFFIX;

#[test]
fn prologue_has_the_upstream_head_and_default_check() {
    let p = build_prologue(1, TOKEN);
    assert!(p.starts_with("__hermes_sudo_pw=; __hermes_sudo_o=(-S -p '')\n"));
    assert!(p.contains("if \\builtin test -n \"$__hermes_sudo_dir\" &&\n"));
    assert!(p.contains(
        "  ( SUDO_ASKPASS=/bin/false sudo -A -V ) </dev/null >/dev/null 2>&1 &&\n"
    ));
    assert!(p.contains(
        "  \\builtin test -x /bin/cat && \\builtin test -x /bin/rm && \\builtin test -x /bin/sleep &&\n"
    ));
    assert!(p.contains(
        "  \\command mkfifo \"$__hermes_sudo_dir/p\" \"$__hermes_sudo_dir/l\" 2>/dev/null &&\n"
    ));
    assert!(p.contains("__hermes_sudo_n=1\n"));
    let timeout_line = format!("__hermes_sudo_t={TOKEN}; __hermes_sudo_g=0\n");
    assert!(p.contains(timeout_line.as_str()));
    assert!(p.contains("      if \\builtin test 1 -eq 0; then \\builtin break; fi\n"));
    assert!(p.ends_with("\\builtin unset __hermes_sudo_pw\n"));
}

#[test]
fn prologue_substitutes_count_timeout_background_and_each_sudo_word() {
    let p = build_prologue_with(3, "47", false, &["sudo", "/usr/bin/sudo"]);
    let checks: Vec<&str> = p.lines().filter(|line| line.contains("-A -V")).collect();
    assert_eq!(
        checks,
        vec![
            "  ( SUDO_ASKPASS=/bin/false sudo -A -V ) </dev/null >/dev/null 2>&1 &&",
            "  ( SUDO_ASKPASS=/bin/false /usr/bin/sudo -A -V ) </dev/null >/dev/null 2>&1 &&",
        ]
    );
    assert_eq!(p.matches("__hermes_sudo_n=3\n").count(), 1);
    assert!(p.contains("__hermes_sudo_t=47; __hermes_sudo_g=0\n"));
    assert!(p.contains("      if \\builtin test 0 -eq 0; then \\builtin break; fi\n"));
    assert!(!p.contains(TOKEN));
    assert!(!p.contains("@COUNT@"));
    assert!(!p.contains("@SUDO_CHECKS@"));
}

#[test]
fn timeout_token_fill_only_touches_the_prologue_once() {
    let prologue = build_prologue(1, TOKEN);
    assert_eq!(
        fill_timeout_token(&prologue, Some(17)),
        build_prologue(1, "47")
    );
    assert_eq!(
        fill_timeout_token(&prologue, None),
        build_prologue(1, "150")
    );
    assert_eq!(
        fill_timeout_token_str(&prologue, "bad"),
        build_prologue(1, "150")
    );
    assert_eq!(
        fill_timeout_token_str(&prologue, " 20 "),
        build_prologue(1, "50")
    );

    let with_reader = format!("{prologue}echo {TOKEN}\n");
    let filled = fill_timeout_token(&with_reader, Some(10));
    let default_filled = build_prologue(1, "40");
    assert!(filled.starts_with(default_filled.as_str()));
    let reader_tail = format!("echo {TOKEN}\n");
    assert!(filled.ends_with(reader_tail.as_str()));

    let plain = format!("echo {TOKEN}");
    assert_eq!(fill_timeout_token(&plain, Some(10)), plain);
}

#[test]
fn capability_probe_is_the_upstream_shell_script() {
    assert!(CAPABILITY_PROBE
        .starts_with("SUDO_ASKPASS=/bin/false sudo -A -V >/dev/null 2>&1 || exit 1\n"));
    assert!(CAPABILITY_PROBE
        .contains("for t in /bin/cat /bin/rm /bin/sleep; do [ -x \"$t\" ] || exit 1; done\n"));
    assert!(CAPABILITY_PROBE.contains("mktemp -d \"${TMPDIR:-/tmp}/hermes-sudo.XXXXXXXXXX\""));
    assert!(CAPABILITY_PROBE.ends_with("rm -rf -- \"$d\"\nexit $r\n"));
}

#[test]
fn own_stdin_or_askpass_options_use_the_stdin_form() {
    let cases: &[(&str, bool)] = &[
        ("sudo id", false),
        ("sudo -S id", true),
        ("sudo -A id", true),
        ("sudo --stdin id", true),
        ("sudo --askpass id", true),
        ("sudo -nS true", true),
        ("sudo -kA id", true),
        ("sudo -u root -S id", true),
        ("sudo -uroot -S id", true),
        ("sudo --user root --stdin id", true),
        ("sudo --user=root -A id", true),
        ("sudo -u S id", false),
        ("sudo -uS id", false),
        ("sudo -pS id", false),
        ("sudo -p 'Pw?' id", false),
        ("sudo -g A id", false),
        ("sudo id -S", false),
        ("sudo -- -S", false),
        ("sudo 2>/dev/null -S id", true),
        ("sudo > out -S true", true),
        ("sudo 2> out -S true", true),
        ("sudo >> out -A true", true),
        ("sudo < in -S true", true),
        ("sudo 2>&1 -S true", true),
        ("sudo >&2 -S true", true),
        ("sudo &> out -S true", true),
        ("sudo &>out -S true", true),
        ("sudo > out id -S", false),
        ("sudo 2>&1 id", false),
        ("sudo id 2>&1 && sudo -S id", true),
        ("sudo id 2>&1 | tail -S", false),
        ("sudo id > -S", false),
        ("printf x | sudo '-S' id", true),
        ("sudo $FLAGS id", true),
        ("echo sudo -S", false),
        ("grep -S sudo file", false),
        ("sudo id; sudo -S id", true),
        ("sudo id\n-S", false),
        ("/usr/bin/sudo -A id", true),
        ("env FOO=1 sudo -A x", true),
        ("bash -c 'sudo -S id'", false),
        ("", false),
    ];
    for (command, expected) in cases {
        assert_eq!(
            has_own_stdin_or_askpass(Some(command)),
            *expected,
            "command: {command:?}"
        );
    }
    assert!(!has_own_stdin_or_askpass(None));
}

#[test]
fn distinct_sudo_words_are_collected_for_the_prologue_checks() {
    assert_eq!(
        sudo_command_words(Some(
            "sudo id -u && /usr/bin/sudo whoami; env FOO=1 sudo true"
        )),
        Some(vec!["sudo".to_string(), "/usr/bin/sudo".to_string()])
    );
    assert_eq!(
        sudo_command_words(Some("'sudo' id && \"/opt/my tools/sudo\" true")),
        Some(vec![
            "'sudo'".to_string(),
            "\"/opt/my tools/sudo\"".to_string()
        ])
    );
    assert_eq!(sudo_command_words(Some("echo hi")), None);
    assert_eq!(sudo_command_words(None), None);
}

#[test]
fn marker_text_inside_the_command_forces_the_stdin_form() {
    let command = format!("echo '{PRE}'; sudo id");
    assert_eq!(sudo_command_words(Some(&command)), None);
}

#[test]
fn background_detection_matches_the_upstream_table() {
    let cases: &[(&str, bool)] = &[
        ("sudo a", false),
        ("sudo a && sudo b", false),
        ("sudo a && sudo b; nohup sleep 20 >/dev/null 2>&1 &", false),
        ("sudo a 2>&1; sleep 5 &", false),
        ("sudo a &> out; sleep 5 &", false),
        ("sleep 5 & sudo a", false),
        ("sudo a\nsleep 5 &", false),
        ("sudo a &", true),
        ("sudo a & wait", true),
        ("sudo a && sudo b &", true),
        ("sudo a | tee log &", true),
        ("( sleep 3; sudo a ) &", true),
        ("{ sleep 3; sudo a; } &", true),
        ("f() { :; sudo a; }; f &", true),
        ("( sudo a; sleep 1 & )", true),
        ("echo hi &", false),
        ("case x in x) sleep 3; sudo a;; esac &", true),
        ("coproc { sleep 3; sudo a; }", true),
    ];
    for (command, expected) in cases {
        assert_eq!(
            has_background_sudo(Some(command)),
            *expected,
            "command: {command:?}"
        );
    }
    assert!(!has_background_sudo(None));
}

#[test]
fn capability_probe_is_cached_and_errors_are_unsupported() {
    let mut cached = None;
    let mut calls = 0;
    let supported = sudo_askpass_supported_once(&mut cached, false, true, false, || {
        calls += 1;
        Ok::<bool, ()>(true)
    });
    assert!(supported);
    assert_eq!(calls, 1);
    assert!(sudo_askpass_supported_once(
        &mut cached,
        false,
        true,
        false,
        || -> Result<bool, ()> { panic!("probe must not run twice") }
    ));

    let mut cached = None;
    let runtime_checked =
        sudo_askpass_supported_once(&mut cached, true, false, true, || -> Result<bool, ()> {
            panic!("runtime-checked backends need no probe")
        });
    assert!(runtime_checked);

    let mut cached = None;
    let unsupported =
        sudo_askpass_supported_once(&mut cached, false, false, false, || -> Result<bool, ()> {
            panic!("backends without probes must not be probed")
        });
    assert!(!unsupported);

    let mut cached = None;
    let mut windows_calls = 0;
    let local_windows = sudo_askpass_supported_once(&mut cached, false, true, true, || {
        windows_calls += 1;
        Ok::<bool, ()>(true)
    });
    assert!(!local_windows);
    assert_eq!(windows_calls, 0);

    let mut cached = None;
    let failed =
        sudo_askpass_supported_once(&mut cached, false, true, false, || Err("probe failed"));
    assert!(!failed);
    assert_eq!(cached, Some(false));
}

#[test]
fn prologue_suffix_and_prefix_are_passed_through_to_the_rewritten_command() {
    assert_eq!(PRE, "SUDO_ASKPASS=\"$__hermes_sudo_dir/a\" ");
    assert_eq!(OPT, " \"${__hermes_sudo_o[@]}\"");
    assert_eq!(TOKEN, "__HERMES_SUDO_ASKPASS_T__");
}
