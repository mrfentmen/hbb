//! Parity oracles for `approval/detection/pipe_launchers.py` @ a6d60ed.
//!
//! The upstream module has no dedicated test file; its observable contract is
//! the pipe-to-shell sink in
//! `tests/approval/test_approval_pipe_shell.py` (launcher chains behind the
//! pipe must flag, non-shell basenames must not) plus the exact fragment
//! strings in `approval/detection/pipe_launchers.py`. These tests pin the
//! table and the exact builder output, then check representative
//! launcher-plus-shell chains through `fancy-regex` (the fragments use
//! possessive/atomic syntax the std `regex` crate rejects).

use fancy_regex::Regex;
use hermes_tools::pipe_launchers::{
    pipe_launcher_re, pipe_launcher_re_for_spec, pipe_launcher_re_with_ws, pipe_wrappers_re,
    PIPE_LAUNCHER_VALUE_FLAGS, PIPE_PATH_PREFIX_RE,
};

fn wrappers_plus_shell() -> Regex {
    Regex::new(&format!(
        r##"^(?:{})(?:bash|sh)(?=['"\s;&|<>)`]|$)"##,
        pipe_wrappers_re(),
    ))
    .expect("wrappers fragment compiles under fancy-regex")
}

#[test]
fn table_holds_thirteen_rows_in_upstream_order() {
    let names: Vec<&str> = PIPE_LAUNCHER_VALUE_FLAGS
        .iter()
        .map(|spec| spec.name)
        .collect();
    assert_eq!(
        names,
        vec![
            "sudo", "doas", "env", "exec", "command", "nohup", "nice", "time", "timeout",
            "stdbuf", "busybox", "setsid", "ionice",
        ]
    );
}

#[test]
fn table_short_and_long_arms_match_upstream() {
    let by_name = |name: &str| {
        PIPE_LAUNCHER_VALUE_FLAGS
            .iter()
            .find(|spec| spec.name == name)
            .unwrap_or_else(|| panic!("missing launcher row: {name}"))
    };
    assert_eq!(by_name("sudo").short, "ugUCDhpRrtT");
    assert_eq!(
        by_name("sudo").long_opts,
        &[
            "user",
            "group",
            "other-user",
            "close-from",
            "chdir",
            "host",
            "prompt",
            "role",
            "type",
            "command-timeout",
            "chroot",
        ][..]
    );
    assert_eq!(by_name("doas").short, "uC");
    assert!(by_name("doas").long_opts.is_empty());
    assert_eq!(by_name("env").short, "uCa");
    assert_eq!(by_name("env").long_opts, &["unset", "chdir", "argv0"][..]);
    assert_eq!(by_name("exec").short, "a");
    assert!(by_name("exec").long_opts.is_empty());
    assert!(by_name("command").short.is_empty());
    assert!(by_name("command").long_opts.is_empty());
    assert!(by_name("nohup").short.is_empty());
    assert_eq!(by_name("nice").short, "n");
    assert_eq!(by_name("nice").long_opts, &["adjustment"][..]);
    assert_eq!(by_name("time").short, "fo");
    assert_eq!(by_name("time").long_opts, &["format", "output"][..]);
    assert_eq!(by_name("timeout").short, "sk");
    assert_eq!(by_name("timeout").long_opts, &["signal", "kill-after"][..]);
    assert_eq!(by_name("stdbuf").short, "ioe");
    assert_eq!(
        by_name("stdbuf").long_opts,
        &["input", "output", "error"][..]
    );
    assert!(by_name("busybox").short.is_empty());
    assert!(by_name("setsid").short.is_empty());
    assert_eq!(by_name("ionice").short, "cnpPu");
    assert_eq!(
        by_name("ionice").long_opts,
        &["class", "classdata", "pid", "pgid", "uid"][..]
    );
}

#[test]
fn path_prefix_fragment_is_verbatim() {
    assert_eq!(
        PIPE_PATH_PREFIX_RE,
        r"(?>(?:[a-zA-Z]:)?(?:[.\w~-]*+[/\\])*+)"
    );
}

#[test]
fn sudo_row_builds_valued_short_and_long_arms() {
    assert_eq!(
        pipe_launcher_re(
            "sudo",
            "ugUCDhpRrtT",
            &[
                "user",
                "group",
                "other-user",
                "close-from",
                "chdir",
                "host",
                "prompt",
                "role",
                "type",
                "command-timeout",
                "chroot"
            ],
        ),
        r"sudo(?:\s++(?>(?-i:-[^\WugUCDhpRrtT\d-]*+[ugUCDhpRrtT])\s++[^\s|;&<>]++|--(?:user|group|other-user|close-from|chdir|host|prompt|role|type|command-timeout|chroot)\s++[^\s|;&<>]++|-[^\s|;&<>]++|\w++=[^\s|;&<>]*+|(?:infinity|\d++(?:\.\d++)?(?:e\d++)?|\.\d++)[smhd]?(?=\s)))*+"
    );
}

#[test]
fn short_only_row_omits_the_long_arm() {
    assert_eq!(
        pipe_launcher_re("exec", "a", &[]),
        r"exec(?:\s++(?>(?-i:-[^\Wa\d-]*+[a])\s++[^\s|;&<>]++|-[^\s|;&<>]++|\w++=[^\s|;&<>]*+|(?:infinity|\d++(?:\.\d++)?(?:e\d++)?|\.\d++)[smhd]?(?=\s)))*+"
    );
}

#[test]
fn bare_row_has_no_valued_arms() {
    assert_eq!(
        pipe_launcher_re("command", "", &[]),
        r"command(?:\s++(?>-[^\s|;&<>]++|\w++=[^\s|;&<>]*+|(?:infinity|\d++(?:\.\d++)?(?:e\d++)?|\.\d++)[smhd]?(?=\s)))*+"
    );
}

#[test]
fn custom_whitespace_atom_threads_through() {
    assert_eq!(
        pipe_launcher_re_with_ws("nice", "n", &["adjustment"], r"[ ]"),
        r"nice(?:[ ]++(?>(?-i:-[^\Wn\d-]*+[n])[ ]++[^\s|;&<>]++|--(?:adjustment)[ ]++[^\s|;&<>]++|-[^\s|;&<>]++|\w++=[^\s|;&<>]*+|(?:infinity|\d++(?:\.\d++)?(?:e\d++)?|\.\d++)[smhd]?(?=\s)))*+"
    );
}

#[test]
fn wrappers_fragment_wraps_every_row_in_order() {
    let wrappers = pipe_wrappers_re();
    assert!(wrappers.starts_with(&format!("(?>{PIPE_PATH_PREFIX_RE}(?:")));
    assert!(wrappers.ends_with(r"\s++)*+"));
    let mut cursor = 0;
    for spec in PIPE_LAUNCHER_VALUE_FLAGS {
        let branch = pipe_launcher_re_for_spec(spec);
        let pos = wrappers[cursor..]
            .find(&branch)
            .unwrap_or_else(|| panic!("wrappers fragment missing row: {}", spec.name));
        cursor += pos + branch.len();
        // Branches are `|`-separated; the next byte is `|` except after the last row.
        if spec.name != "ionice" {
            assert_eq!(&wrappers[cursor..cursor + 1], "|");
            cursor += 1;
        }
    }
}

// Launcher chains from test_approval_pipe_shell.py: the wrappers fragment must
// let each of these reach the shell token.
#[test]
fn launcher_chains_reach_the_shell() {
    let re = wrappers_plus_shell();
    for chain in [
        "sudo bash",
        "sudo -E bash",
        "sudo -u root bash",
        "sudo -iu root bash",
        "sudo setsid bash",
        "doas sh",
        "env FOO=1 sh",
        "env -i PATH=/bin bash",
        "/usr/bin/env bash",
        "busybox sh",
        "timeout 60 bash",
        "timeout -s KILL 60 bash",
        "timeout infinity bash",
        "time -p bash",
        "exec -a x bash",
        "setsid -w bash",
        "ionice -c3 bash",
        "bash",
    ] {
        assert!(
            re.is_match(chain).expect("fancy-regex match"),
            "not reached: {chain:?}"
        );
    }
}

// Non-shell basenames from the same upstream test must not read as a shell.
#[test]
fn non_shell_basenames_do_not_match() {
    let re = wrappers_plus_shell();
    for chain in [
        "sudo -u bash cat",
        "timeout 60 jq",
        "busybox tar",
        "env bash-helper",
    ] {
        assert!(
            !re.is_match(chain).expect("fancy-regex match"),
            "false positive: {chain:?}"
        );
    }
}
