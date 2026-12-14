//! Launcher option table for the pipe-to-shell sink.
//!
//! PARITY: `approval/detection/pipe_launchers.py` @ a6d60ed (39 LOC, ported 1:1).
//!
//! The pipe-to-shell rule lets the shell sit behind launcher words
//! (`sudo -u root -E`, `env -i A=1`, `/usr/bin/env`, `timeout 60`,
//! `busybox`). Each launcher runs its trailing words as a command, so the
//! fragment built here tells the sink how many following words each launcher
//! may swallow before the shell token. Per-launcher rows (not one shared
//! table) keep a bare flag (`time -p`, `exec -a x`) from swallowing the shell
//! name as its value while `sudo -u` still takes one.
//!
//! The fragments use possessive quantifiers (`++`, `*+`) and atomic groups
//! (`(?>...)`) for linear scans. They compile under `fancy-regex` (like the
//! upstream `regex`-module grammar), not under the std `regex` crate, which
//! rejects both. Compiling or anchoring the sink stays with the caller; this
//! module only builds the exact upstream strings.

/// One launcher row: the command name, the short flags taking a separate
/// value word, and the long options taking a separate value word.
///
/// PARITY: one `_PIPE_LAUNCHER_VALUE_FLAGS` entry. `short` holds the flag
/// letters for the `(?-i:-[^\W{short}\d-]*+[{short}])` valued-short arm;
/// `long_opts` holds the `--(?:a|b)` valued-long arm. Empty means that arm is
/// absent (bare flags, `VAR=value`, and durations still parse).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PipeLauncherSpec {
    pub name: &'static str,
    pub short: &'static str,
    pub long_opts: &'static [&'static str],
}

/// PARITY: `_PIPE_LAUNCHER_VALUE_FLAGS` keys and values in upstream order.
pub static PIPE_LAUNCHER_VALUE_FLAGS: &[PipeLauncherSpec] = &[
    PipeLauncherSpec {
        name: "sudo",
        short: "ugUCDhpRrtT",
        long_opts: &[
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
        ],
    },
    PipeLauncherSpec {
        name: "doas",
        short: "uC",
        long_opts: &[],
    },
    // `-S STRING` is the command itself (split into words), never a swallowed value.
    PipeLauncherSpec {
        name: "env",
        short: "uCa",
        long_opts: &["unset", "chdir", "argv0"],
    },
    PipeLauncherSpec {
        name: "exec",
        short: "a",
        long_opts: &[],
    },
    PipeLauncherSpec {
        name: "command",
        short: "",
        long_opts: &[],
    },
    PipeLauncherSpec {
        name: "nohup",
        short: "",
        long_opts: &[],
    },
    PipeLauncherSpec {
        name: "nice",
        short: "n",
        long_opts: &["adjustment"],
    },
    PipeLauncherSpec {
        name: "time",
        short: "fo",
        long_opts: &["format", "output"],
    },
    PipeLauncherSpec {
        name: "timeout",
        short: "sk",
        long_opts: &["signal", "kill-after"],
    },
    PipeLauncherSpec {
        name: "stdbuf",
        short: "ioe",
        long_opts: &["input", "output", "error"],
    },
    PipeLauncherSpec {
        name: "busybox",
        short: "",
        long_opts: &[],
    },
    PipeLauncherSpec {
        name: "setsid",
        short: "",
        long_opts: &[],
    },
    PipeLauncherSpec {
        name: "ionice",
        short: "cnpPu",
        long_opts: &["class", "classdata", "pid", "pgid", "uid"],
    },
];

/// PARITY: `_PIPE_PATH_PREFIX_RE` verbatim.
pub const PIPE_PATH_PREFIX_RE: &str = r"(?>(?:[a-zA-Z]:)?(?:[.\w~-]*+[/\\])*+)";

/// Duration operand shared by every launcher row (notably `timeout 60 bash`,
/// `timeout infinity bash`).
///
/// PARITY: the `duration` arm inside `_pipe_launcher_re`.
pub const PIPE_LAUNCHER_DURATION_RE: &str =
    r"(?:infinity|\d++(?:\.\d++)?(?:e\d++)?|\.\d++)[smhd]?(?=\s)";

/// Build one launcher fragment with an explicit whitespace atom.
///
/// PARITY: `_pipe_launcher_re(name, short, long_opts, ws)`.
pub fn pipe_launcher_re_with_ws(
    name: &str,
    short: &str,
    long_opts: &[&str],
    ws: &str,
) -> String {
    let mut valued: Vec<String> = Vec::with_capacity(2);
    if !short.is_empty() {
        valued.push(format!(
            "(?-i:-[^\\W{short}\\d-]*+[{short}]){ws}++[^\\s|;&<>]++"
        ));
    }
    if !long_opts.is_empty() {
        valued.push(format!(
            "--(?:{}){ws}++[^\\s|;&<>]++",
            long_opts.join("|")
        ));
    }
    let mut args = valued;
    args.push(r"-[^\s|;&<>]++".to_string());
    args.push(r"\w++=[^\s|;&<>]*+".to_string());
    args.push(PIPE_LAUNCHER_DURATION_RE.to_string());
    format!("{name}(?:{ws}++(?>{}))*+", args.join("|"))
}

/// Build one launcher fragment with the default whitespace atom (`\s`).
///
/// PARITY: `_pipe_launcher_re(name, short, long_opts)` with the default
/// `ws=r"\s"`.
pub fn pipe_launcher_re(name: &str, short: &str, long_opts: &[&str]) -> String {
    pipe_launcher_re_with_ws(name, short, long_opts, r"\s")
}

/// Build the fragment for one table row.
///
/// PARITY: `_pipe_launcher_re(n, *f)` at the `_PIPE_WRAPPERS_RE` call site.
pub fn pipe_launcher_re_for_spec(spec: &PipeLauncherSpec) -> String {
    pipe_launcher_re(spec.name, spec.short, spec.long_opts)
}

/// Build the shared launcher-prefix fragment for the pipe-to-shell sink.
///
/// PARITY: `_PIPE_WRAPPERS_RE` verbatim construction (path prefix, one
/// alternation branch per table row in order, trailing `\s++`, all possessive).
pub fn pipe_wrappers_re() -> String {
    let branches: Vec<String> = PIPE_LAUNCHER_VALUE_FLAGS
        .iter()
        .map(pipe_launcher_re_for_spec)
        .collect();
    format!("(?>{PIPE_PATH_PREFIX_RE}(?:{})\\s++)*+", branches.join("|"))
}
