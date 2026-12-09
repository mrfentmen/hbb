//! Same-string download-then-run detection for the approval gate.
//!
//! PARITY: `approval/detection/fetch_exec.py` @ a6d60ed (205 LOC, ported 1:1
//! at the behavior level).
//!
//! A `curl`/`wget` fetch writes FILE (`-o`/`-O`/`--output`/`>`) and a later
//! command in the same string runs that FILE (via a shell, `source`/`.`,
//! `./FILE` or the bare path). Cross-call download-then-exec is out of reach
//! of a stateless detector.
//!
//! Two linear steps instead of one backreferencing regex: step 1 collects
//! targets per fetch segment, step 2 checks each later command start against
//! that set.
//!
//! SELF-CONTAINED: `pipe_launchers` (launcher table + fragment builders) and
//! `shell_heredoc` (`mask_heredoc_bodies_for_shell_scan`) are not ported yet,
//! so this module inlines exact copies of the fragments it needs (launcher
//! table order, `_pipe_launcher_re`, path prefix, heredoc state machine).
//! When those ports land, delete the inlined copies and depend on them.
//!
//! DOCUMENTED DIVERGENCES:
//! - `search` returns the covering run span `(start, end)` instead of a
//!   `re.Match`; callers only need truthiness + span (upstream `patterns.py`
//!   uses the match the same way, via its description rule).
//! - Offsets are byte offsets; upstream uses code-point offsets. Identical
//!   for ASCII, which covers every shell metacharacter the matcher acts on.
//! - A regex-engine resource error is treated as "no match" for that scan.
//!   The patterns are static and cannot fail to compile, so this only fires
//!   on pathological backtracking limits; every other rule still scans the
//!   raw command.
//! - `#` comments and blank checks in the heredoc scanner use ASCII
//!   whitespace only (upstream uses Unicode `isspace`). An exotic blank
//!   leaves the body visible (fail closed, may over-block).

use std::collections::HashMap;

use fancy_regex::{Captures, Regex};
use once_cell::sync::Lazy;
use parking_lot::Mutex;

// ---------------------------------------------------------------------------
// Inlined launcher table (from `approval/detection/pipe_launchers.py`).
// ---------------------------------------------------------------------------

/// One launcher row: name, short flags taking a separate value word, long
/// options taking a separate value word.
///
/// PARITY: one `_PIPE_LAUNCHER_VALUE_FLAGS` entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PipeLauncherSpec {
    name: &'static str,
    short: &'static str,
    long_opts: &'static [&'static str],
}

/// PARITY: `_PIPE_LAUNCHER_VALUE_FLAGS` keys and order verbatim.
static PIPE_LAUNCHER_VALUE_FLAGS: &[PipeLauncherSpec] = &[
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
    // `-S STRING` is the command itself, never a swallowed value.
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
const PIPE_PATH_PREFIX_RE: &str = r"(?>(?:[a-zA-Z]:)?(?:[.\w~-]*+[/\\])*+)";

/// PARITY: the `duration` arm inside `_pipe_launcher_re`.
const PIPE_LAUNCHER_DURATION_RE: &str =
    r"(?:infinity|\d++(?:\.\d++)?(?:e\d++)?|\.\d++)[smhd]?(?=\s)";

/// PARITY: `_pipe_launcher_re(name, short, long_opts, ws)`.
fn pipe_launcher_re_with_ws(name: &str, short: &str, long_opts: &[&str], ws: &str) -> String {
    let mut valued: Vec<String> = Vec::with_capacity(2);
    if !short.is_empty() {
        valued.push(format!(
            "(?-i:-[^\\W{short}\\d-]*+[{short}]){ws}++[^\\s|;&<>]++",
            short = short,
            ws = ws
        ));
    }
    if !long_opts.is_empty() {
        valued.push(format!(
            "--(?:{opts}){ws}++[^\\s|;&<>]++",
            opts = long_opts.join("|"),
            ws = ws
        ));
    }
    let mut args = valued;
    args.push(r"-[^\s|;&<>]++".to_string());
    args.push(r"\w++=[^\s|;&<>]*+".to_string());
    args.push(PIPE_LAUNCHER_DURATION_RE.to_string());
    format!(
        "{name}(?:{ws}++(?>{args}))*+",
        name = name,
        ws = ws,
        args = args.join("|")
    )
}

/// PARITY: `_launcher_wrappers_re(ws)`.
fn launcher_wrappers_re(ws: &str) -> String {
    let branches: Vec<String> = PIPE_LAUNCHER_VALUE_FLAGS
        .iter()
        .map(|s| pipe_launcher_re_with_ws(s.name, s.short, s.long_opts, ws))
        .collect();
    format!(
        "(?>{prefix}(?:{branches}){ws}++)*+",
        prefix = PIPE_PATH_PREFIX_RE,
        branches = branches.join("|"),
        ws = ws
    )
}

// ---------------------------------------------------------------------------
// Shared fragments and static regexes.
// ---------------------------------------------------------------------------

/// PARITY: `_H` (horizontal whitespace; the run matcher never crosses `\n`).
const H_WS: &str = r"[^\S\n]";

/// PARITY: `_SCRIPT_INTERPRETERS_RE`.
const SCRIPT_INTERPRETERS_RE: &str = r"python[0-9.]*+|perl|ruby|node|php|pwsh|powershell|cmd";

/// PARITY: `_SHELL_CHECK_FLAG` (every flag must be the syntax-check flag).
const SHELL_CHECK_FLAG_SRC: &str = r"-[vx]*+n[nvx]*+";

static FETCH_DEFAULT_WRITER_SRC: &str = r"(?i)\b(?:curl|wget)\b";
static SEGMENT_END_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[\n;&|]").expect("fetch segment-end re"));
/// PARITY: `_TARGET_RE`.
static TARGET_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)(?:\s-[a-z]*o\s*+|\s--output(?:-document)?(?:=|\s++)|>[>]?\s*+)['\"]?([^\s;&|<>'\"`()]++)",
    )
    .expect("fetch target re")
});
/// PARITY: `_LOOKUP_ONLY_RE` (`command -v`/`-V` only looks the name up).
static LOOKUP_ONLY_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\bcommand(?:\s+-[a-uw-zA-UW-Z]+)*\s+-[a-zA-Z]*[vV]")
        .expect("fetch lookup-only re")
});
/// PARITY: `_CURL_REMOTE_NAME_RE`.
static CURL_REMOTE_NAME_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"\s(?:-([A-Za-z]++)|--remote-name(?:-all)?)(?=\s|$)").expect("curl remote-name re")
});
/// PARITY: `_URL_RE`.
static URL_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(?<![a-z0-9+.-])[a-z][a-z0-9+.-]*+://[^\s;&|<>'\"`()]++")
        .expect("fetch url re")
});
/// PARITY: `_REDIRECT_RE`.
static REDIRECT_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"\d*+[<>]++&?+\s*+[^\s<>]*+").expect("fetch redirect re")
});
/// PARITY: `_ARGS_RE` (`2>&1` is a redirection, not a list operator).
static ARGS_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?:[^\n;&|)`]|(?<=[<>])&)*+").expect("fetch args re")
});
/// PARITY: `_STDIN_RE`.
static STDIN_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?<![<\S])0?<(?![<(&])\s*+([^\s<>]++)").expect("fetch stdin re")
});

/// Fullmatch-anchored option/value grammars for `_split_args` / `_check_only`.
static SHELL_OPT_FULL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(?:[-+]\S*)$").expect("shell option re"));
static DEFAULT_OPT_FULL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(?:-\S*)$").expect("default option re"));
static CMD_OPT_FULL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(?:/\S*|(?i:call))$").expect("cmd option re"));
static SHELL_VAL_FULL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(?:[-+][a-zA-Z]*[oO])$").expect("shell value re"));
static PYTHON_VAL_FULL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(?:-[WX])$").expect("python value re"));
static NODE_VAL_FULL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(?:-r|--require|--import)$").expect("node value re")
});
static RUBY_VAL_FULL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(?:-[rI])$").expect("ruby value re"));
static PS_VAL_FULL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(?:(?i)-(?:ep|ex\w*|w\w*|config\w*))$").expect("ps value re")
});
static NEVER_FULL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(?:(?!))$").expect("never-match re"));
static SHELL_CHECK_FULL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&format!("^(?:{SHELL_CHECK_FLAG_SRC})$")).expect("shell check-flag re")
});
static NODE_CHECK_FULL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(?:-c|--check)$").expect("node check-flag re"));
static RUBY_CHECK_FULL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(?:-w?c[cw]*+)$").expect("ruby check-flag re"));
static PHP_CHECK_FULL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(?:-l)$").expect("php check-flag re"));
static DASH_S_FULL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(?:-[a-zA-Z]*s[a-zA-Z]*)$").expect("dash-s flag re")
});

/// PARITY: the `carrier` fragment (a command string handed to a shell or
/// `su` is a command line too).
fn build_carrier(shell_names_re: &str, wrappers: &str) -> String {
    format!(
        r"(?:['\"]?{prefix}(?:{shells}|pwsh|powershell|cmd|su)(?:\.exe)?['\"]?(?:{h}++[^\s'\";&|)`]++)*?{h}++[-/](?:[a-z]*c|command){h}++['\"]{h}*+{wrappers})?",
        prefix = PIPE_PATH_PREFIX_RE,
        shells = shell_names_re,
        h = H_WS,
        wrappers = wrappers,
    )
}

/// PARITY: `self._run_re` (the optional `prog`/`flags` branch plus the
/// mandatory `file` word and terminator).
fn build_run_pattern(shell_names_re: &str, wrappers: &str, carrier: &str) -> String {
    format!(
        r"(?i)[;&|\n(]\s*+(?:(?:[{{!]|if|then|do|else|elif|while|until){h}++)*+(?:\w++=\S*+{h}++)*+{wrappers}{carrier}(?:(?P<prog>['\"]?{prefix}(?P<tool>{shells}|{interps})(?:\.exe)?['\"]?){h}++(?P<flags>(?:-\S++{h}++)*+)(?:<{h}*+)?|(?:source|\.|call){h}++)?['\"]?(?:\./)?(?P<file>[^\s;&|<>'\"`()]++)(?=[\s;&|)`'\"]|$)",
        h = H_WS,
        wrappers = wrappers,
        carrier = carrier,
        prefix = PIPE_PATH_PREFIX_RE,
        shells = shell_names_re,
        interps = SCRIPT_INTERPRETERS_RE,
    )
}

/// PARITY: the `tool` fragment with a named program group.
fn build_tool(shell_names_re: &str, group: &str) -> String {
    format!(
        r"['\"]?{prefix}(?P<{group}>{shells}|{interps})(?:\.exe)?['\"]?",
        prefix = PIPE_PATH_PREFIX_RE,
        group = group,
        shells = shell_names_re,
        interps = SCRIPT_INTERPRETERS_RE,
    )
}

/// PARITY: the `read` fragment (`$(cat f)`, `$(< f)`, `` `cat f` ``,
/// `<(cat f)`). The outer `(?:` is deliberately left unclosed here: the
/// assembled pattern adds the `| cat ... | shell` alternative before closing
/// it, exactly like upstream.
const READ_TEMPLATE: &str = r"(?:\$\(\s*+(?:cat\s++|<\s*+)|`\s*+cat\s++|\(\s*+cat\s++)['\"]?(?:\./)?(?P<file>[^\s;&|<>'\"`()]++)";

/// PARITY: `self._read_run_re`.
fn build_read_run_pattern(
    shell_names_re: &str,
    wrappers: &str,
    carrier: &str,
    rtool: &str,
    ptool: &str,
) -> String {
    format!(
        r"(?i)[;&|\n(]\s*+(?:(?:[{{!]|if|then|do|else|elif|while|until){h}++)*+(?:\w++=\S*+{h}++)*+{wrappers}{carrier}(?:(?:(?:eval|source|\.|{rtool}(?P<rflags>(?:{h}++(?![$`<'\"])[^\s;&|)`]++)*?)){h}++))?['\"]?{read}|cat{h}++['\"]?(?:\./)?(?P<piped>[^\s;&|<>'\"`()]++)['\"]?{h}*+\|(?!\|)&?\s*+{wrappers}{ptool}(?=[\s;&|)`'\"]|$)(?P<pargs>(?:{h}++[^\s;&|)`]++)*+))",
        h = H_WS,
        wrappers = wrappers,
        carrier = carrier,
        rtool = rtool,
        read = READ_TEMPLATE,
        ptool = ptool,
    )
}

/// PARITY: one `_PS_READ` instantiation with a named file group.
fn ps_read(group: &str) -> String {
    format!(
        r"\b(?:gc|get-content|cat|type)(?:[^\S\n]++-\w++)*+[^\S\n]++['\"]?(?P<{group}>[^\s;&|<>'\"`()]++)",
        group = group,
    )
}

/// PARITY: `_PS_READ_RUN_RE` (PowerShell `iex` / script-block / pipe /
/// dot-source shapes that run FILE's content).
static PS_READ_RUN_RE: Lazy<Regex> = Lazy::new(|| {
    let pattern = format!(
        r"(?i)\b(?:iex|invoke-expression)\b(?:[^\S\n]++-command\b)?(?:[($'\"]|[^\S\n])*+{iex}|\[scriptblock\]::create\((?:[($'\"]|[^\S\n])*+{block}|{piped}['\"]?(?:[^\S\n]++-\w++)*+[^\S\n]*+\|[^\S\n]*+(?:iex|invoke-expression)\b|(?<=[\"'{{;(])[^\S\n]*+[.&][^\S\n]++['\"]?(?P<sourced>[^\s;&|<>'\"`()]++))",
        iex = ps_read("iex"),
        block = ps_read("block"),
        piped = ps_read("piped"),
    );
    Regex::new(&pattern).expect("ps read-run re")
});

// ---------------------------------------------------------------------------
// Small helpers.
// ---------------------------------------------------------------------------

/// PARITY: `_base` (basename on both sides, so `> /tmp/j; cd /tmp; sh j`
/// still matches).
fn base_name(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_string()
}

fn fullmatch(re: &Regex, s: &str) -> bool {
    re.is_match(s).unwrap_or(false)
}

/// Leftmost-match scan from `start`, mirroring `finditer(text, start)`.
/// Positions stay absolute (no slicing), so lookbehinds see real context.
fn find_all_from<'t>(re: &Regex, text: &'t str, start: usize) -> Vec<Captures<'t>> {
    let mut out = Vec::new();
    let mut pos = start.min(text.len());
    while pos <= text.len() {
        let caps = match re.captures_from_pos(text, pos) {
            Ok(Some(c)) => c,
            _ => break,
        };
        let end = match caps.get(0) {
            Some(m) => m.end(),
            None => break,
        };
        out.push(caps);
        if end > pos {
            pos = end;
        } else {
            // None of these patterns match empty; guard anyway.
            break;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// The matcher.
// ---------------------------------------------------------------------------

/// PARITY: `DownloadThenRunMatcher`.
///
/// `search(text)` returns the span covering the run of a just-downloaded
/// file, or `None`.
#[derive(Clone)]
pub struct DownloadThenRunMatcher {
    writer_re: Regex,
    run_re: Regex,
    read_run_re: Regex,
    shell_check_names: Vec<String>,
}

impl DownloadThenRunMatcher {
    /// PARITY: `DownloadThenRunMatcher(shell_names_re)` with the default
    /// `curl|wget` writer.
    pub fn new(shell_names_re: &str) -> Self {
        Self::with_writer(shell_names_re, FETCH_DEFAULT_WRITER_SRC)
    }

    /// PARITY: `DownloadThenRunMatcher(shell_names_re, writer_re=...)`.
    /// `writer_pattern` is the writer regex source (e.g. `\bcat\b` for the
    /// heredoc `cat`-writer cache, which is case-sensitive upstream).
    pub fn with_writer(shell_names_re: &str, writer_pattern: &str) -> Self {
        let wrappers = launcher_wrappers_re(H_WS);
        let carrier = build_carrier(shell_names_re, &wrappers);
        let run_re = Regex::new(&build_run_pattern(shell_names_re, &wrappers, &carrier))
            .expect("fetch_exec run re");
        let read_run_re = Regex::new(&build_read_run_pattern(
            shell_names_re,
            &wrappers,
            &carrier,
            &build_tool(shell_names_re, "rtool"),
            &build_tool(shell_names_re, "ptool"),
        ))
        .expect("fetch_exec read-run re");
        Self {
            writer_re: Regex::new(writer_pattern).expect("fetch_exec writer re"),
            run_re,
            read_run_re,
            shell_check_names: shell_names_re.split('|').map(str::to_lowercase).collect(),
        }
    }

    /// The check-flag pattern for a lowercased tool name, if it has one.
    fn check_pattern(&self, tool: &str) -> Option<&Regex> {
        if self.shell_check_names.iter().any(|n| n == tool) {
            return Some(&*SHELL_CHECK_FULL);
        }
        match tool {
            "node" => Some(&*NODE_CHECK_FULL),
            "ruby" => Some(&*RUBY_CHECK_FULL),
            "php" => Some(&*PHP_CHECK_FULL),
            _ => None,
        }
    }

    /// PARITY: `_syntax_check_only` (syntax-check-only runs parse FILE
    /// without running it: every flag must be the check flag).
    fn syntax_check_only(&self, run: &Captures) -> bool {
        let tool = run.name("tool").map(|m| m.as_str().to_lowercase()).unwrap_or_default();
        let Some(re) = self.check_pattern(&tool) else {
            return false;
        };
        let Some(flags) = run.name("flags") else {
            return false;
        };
        let words: Vec<&str> = flags.as_str().split_whitespace().collect();
        !words.is_empty() && words.iter().all(|f| fullmatch(re, f))
    }

    /// PARITY: `_split_args` (`(options, words from the operand on)`:
    /// option values are not operands).
    fn split_args<'w>(&self, tool: &str, words: &[&'w str]) -> (Vec<&'w str>, Vec<&'w str>) {
        let shell = self.shell_check_names.iter().any(|n| n == tool);
        let (option_re, value_re): (&Regex, &Regex) = if shell {
            (&*SHELL_OPT_FULL, &*SHELL_VAL_FULL)
        } else if tool == "cmd" {
            (&*CMD_OPT_FULL, &*NEVER_FULL)
        } else if tool.starts_with("python") {
            (&*DEFAULT_OPT_FULL, &*PYTHON_VAL_FULL)
        } else if tool == "node" {
            (&*DEFAULT_OPT_FULL, &*NODE_VAL_FULL)
        } else if tool == "ruby" {
            (&*DEFAULT_OPT_FULL, &*RUBY_VAL_FULL)
        } else if tool == "pwsh" || tool == "powershell" {
            (&*DEFAULT_OPT_FULL, &*PS_VAL_FULL)
        } else {
            (&*DEFAULT_OPT_FULL, &*NEVER_FULL)
        };
        let mut flags = Vec::new();
        let mut i = 0;
        while i < words.len() && fullmatch(option_re, words[i]) {
            flags.push(words[i]);
            i += if fullmatch(value_re, words[i]) { 2 } else { 1 };
        }
        let rest = if i < words.len() {
            words[i..].to_vec()
        } else {
            Vec::new()
        };
        (flags, rest)
    }

    /// PARITY: `_check_only`.
    fn check_only(&self, tool: &str, flags: &[&str]) -> bool {
        let Some(re) = self.check_pattern(tool) else {
            return false;
        };
        !flags.is_empty() && flags.iter().all(|f| fullmatch(re, f))
    }

    /// PARITY: `_operand_ran` (`bash -o pipefail job.sh`,
    /// `powershell -ExecutionPolicy Bypass -File .\j.ps1`: the real operand).
    fn operand_ran(
        &self,
        run: &Captures,
        text: &str,
        targets: &HashMap<String, usize>,
    ) -> bool {
        let tool = run.name("tool").map(|m| m.as_str().to_lowercase()).unwrap_or_default();
        let prog_end = match run.name("prog") {
            Some(m) => m.end(),
            None => return false,
        };
        let suffix = &text[prog_end..];
        let args_len = ARGS_RE.find(suffix).ok().flatten().map(|m| m.end()).unwrap_or(0);
        let args = &suffix[..args_len];
        let redacted = REDIRECT_RE.replace_all(args, " ");
        let words: Vec<&str> = redacted.split_whitespace().collect();
        let (flags, rest) = self.split_args(&tool, &words);
        let operand: Option<String> = match rest.first() {
            Some(w) => Some(w.to_string()),
            None => STDIN_RE
                .captures(args)
                .ok()
                .flatten()
                .and_then(|c| c.get(1).map(|m| m.as_str().to_string()))
                .flatten(),
        };
        let Some(op) = operand else {
            return false;
        };
        if self.check_only(&tool, &flags) {
            return false;
        }
        let run_start = run.get(0).map(|m| m.start()).unwrap_or(text.len());
        run_start
            >= targets
                .get(&base_name(
                    &op.trim_matches(|c| c == '\'' || c == '"').replace('\\', "/"),
                ))
                .copied()
                .unwrap_or(text.len())
    }

    /// PARITY: `_runs_content` (`bash -n <(cat f)`, `cat f | bash -n` and
    /// `cat f | python3 -m json.tool` don't run f).
    fn runs_content(&self, read: &Captures) -> bool {
        let tool = read
            .name("rtool")
            .or_else(|| read.name("ptool"))
            .map(|m| m.as_str().to_lowercase())
            .unwrap_or_default();
        let args_src = read
            .name("rflags")
            .map(|m| m.as_str())
            .or_else(|| read.name("pargs").map(|m| m.as_str()))
            .unwrap_or("");
        let redacted = REDIRECT_RE.replace_all(args_src, " ");
        let words: Vec<&str> = redacted.split_whitespace().collect();
        let (flags, rest) = self.split_args(&tool, &words);
        if self.check_only(&tool, &flags) {
            return false;
        }
        // A piped program reads its code from stdin unless a script or
        // -c/-m operand comes first.
        let shell = self.shell_check_names.iter().any(|n| n == tool);
        match read.name("piped") {
            // `bash other.sh "$(cat f)"` hands f's content to other.sh.
            None => rest.is_empty(),
            Some(_) => {
                rest.is_empty()
                    || flags
                        .iter()
                        .any(|f| *f == "-" || (shell && fullmatch(&DASH_S_FULL, f)))
            }
        }
    }

    /// PARITY: `search`.
    pub fn search(&self, text: &str) -> Option<(usize, usize)> {
        // Step 1: downloaded FILE -> where its download ends.
        let mut targets: HashMap<String, usize> = HashMap::new();
        let mut pos = 0usize;
        while pos <= text.len() {
            let caps = match self.writer_re.captures_from_pos(text, pos) {
                Ok(Some(c)) => c,
                _ => break,
            };
            let (fetch_end, fetch_word) = {
                let m = caps.get(0).expect("writer group 0 participates");
                (m.end(), m.as_str().to_lowercase())
            };
            let seg_end = SEGMENT_END_RE
                .captures_from_pos(text, fetch_end)
                .ok()
                .flatten()
                .and_then(|c| c.get(0).map(|m| m.start()))
                .unwrap_or(text.len());
            let seg = &text[fetch_end..seg_end];
            for t in find_all_from(&TARGET_RE, seg, 0) {
                if let Some(g) = t.get(1) {
                    targets
                        .entry(base_name(g.as_str()))
                        .or_insert(fetch_end + g.end());
                }
            }
            // `curl -O` / `--remote-name` saves under the URL's basename,
            // not an operand (`curl -fsSLO URL`).
            if fetch_word == "curl" {
                let mut remote = false;
                for r in find_all_from(&CURL_REMOTE_NAME_RE, seg, 0) {
                    let hit = match r.get(1) {
                        None => true,
                        Some(g) => g.as_str().contains('O'),
                    };
                    if hit {
                        remote = true;
                        break;
                    }
                }
                if remote {
                    for u in find_all_from(&URL_RE, seg, 0) {
                        if let Some(g) = u.get(0) {
                            let raw = g.as_str();
                            let name = raw
                                .split('?')
                                .next()
                                .unwrap_or("")
                                .split('#')
                                .next()
                                .unwrap_or("")
                                .trim_end_matches('/')
                                .rsplit('/')
                                .next()
                                .unwrap_or("");
                            if !name.is_empty() {
                                targets.entry(name.to_string()).or_insert(seg_end);
                            }
                        }
                    }
                }
            }
            // One segment scan per fetch segment, never per fetch word.
            pos = seg_end;
        }
        if targets.is_empty() {
            return None;
        }
        // Step 2: each later command start against that set.
        let floor = targets.values().copied().min().unwrap_or(0);
        for run in find_all_from(&self.run_re, text, floor) {
            let (run_start, run_end) = {
                let m = run.get(0).expect("run group 0 participates");
                (m.start(), m.end())
            };
            let prog = run
                .name("prog")
                .map(|m| m.as_str().trim_matches(|c| c == '\'' || c == '"'))
                .unwrap_or("");
            // A path-qualified program word can itself be the download
            // (`./node.exe --version`).
            let prog_ran = prog.contains('/')
                && run_start >= targets.get(&base_name(prog)).copied().unwrap_or(text.len());
            let file = run.name("file").map(|m| m.as_str()).unwrap_or("");
            let mut file_ran = run_start
                >= targets
                    .get(&base_name(file))
                    .copied()
                    .unwrap_or(text.len())
                && !self.syntax_check_only(&run);
            if !file_ran && run.name("tool").is_some() && self.operand_ran(&run, text, &targets) {
                file_ran = true;
            }
            // `command -v`/`-V` only looks the name up.
            let lookup = LOOKUP_ONLY_RE.is_match(&text[run_start..run_end]).unwrap_or(false);
            if (prog_ran || file_ran) && !lookup {
                return Some((run_start, run_end));
            }
        }
        for read in find_all_from(&self.read_run_re, text, floor) {
            let (read_start, read_end) = {
                let m = read.get(0).expect("read group 0 participates");
                (m.start(), m.end())
            };
            let file = read
                .name("file")
                .or_else(|| read.name("piped"))
                .map(|m| m.as_str())
                .unwrap_or("");
            if read_start >= targets.get(&base_name(file)).copied().unwrap_or(text.len())
                && self.runs_content(&read)
            {
                return Some((read_start, read_end));
            }
        }
        for read in find_all_from(&PS_READ_RUN_RE, text, floor) {
            let (read_start, read_end) = {
                let m = read.get(0).expect("ps group 0 participates");
                (m.start(), m.end())
            };
            let value = read
                .name("sourced")
                .or_else(|| read.name("piped"))
                .or_else(|| read.name("block"))
                .or_else(|| read.name("iex"))
                .map(|m| m.as_str().replace('\\', "/"))
                .unwrap_or_default();
            if read_start >= targets.get(&base_name(&value)).copied().unwrap_or(text.len()) {
                return Some((read_start, read_end));
            }
        }
        None
    }
}

// ---------------------------------------------------------------------------
// Inlined heredoc masking (from `approval/detection/shell_heredoc.py`).
// ---------------------------------------------------------------------------

/// PARITY: `_VALUE_ONLY_WRAPPERS` — wrappers that take only numeric/flag
/// operands, so no option can smuggle a command string.
const VALUE_ONLY_WRAPPERS_SRC: &str = r"(?:(?:[A-Za-z0-9_./-]+/)?(?:timeout(?:\s+(?:-s\s*[\w.]+|--(?:signal|kill-after)=[\w.]+|--?[a-z][-a-z]*))*\s+\d+(?:\.\d+)?[smhd]?|nice(?:\s+-n\s*-?\d+|\s+-\d+)?|nohup|stdbuf(?:\s+-[ioe]\s*[0-9LKMG]+)*|ionice(?:\s+-[cn]\s*\d+)*)\s+)*";

fn consumer_prefix() -> String {
    format!(
        r"^\s*(?:[A-Z_][A-Z0-9_]*=\S+\s+)*(?:env\s+)?{wrappers}(?:[A-Za-z0-9_./-]+/)?",
        wrappers = VALUE_ONLY_WRAPPERS_SRC,
    )
}

/// PARITY: `_INERT_HEREDOC_CONSUMER_RE` (code consumers: python, osascript,
/// cat — bodies are data for that interpreter).
static INERT_CONSUMER_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&format!(
        r"(?i){prefix}(?:python(?:3(?:\.\d+)?)?|osascript|cat)(?=\s|$)",
        prefix = consumer_prefix(),
    ))
    .expect("inert heredoc consumer re")
});

/// PARITY: `_STRICT_INERT_HEREDOC_CONSUMER_RE` / `_DATA_HEREDOC_CONSUMER_RE`
/// (data consumers: `cat` only).
static STRICT_CONSUMER_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&format!(
        r"(?i){prefix}(?:cat)(?=\s|$)",
        prefix = consumer_prefix(),
    ))
    .expect("strict heredoc consumer re")
});

/// PARITY: `_PIPE_FILTER_RE` (bare text-filter names only).
static PIPE_FILTER_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^\s*(?:grep|egrep|fgrep|head|tail|uniq|wc|cut|tr|column|jq|cat)(?=\s|$)")
        .expect("heredoc pipe filter re")
});

/// Byte length of the UTF-8 char starting at `byte`.
fn utf8_len(byte: u8) -> usize {
    if byte < 0x80 {
        1
    } else if byte >> 5 == 0b110 {
        2
    } else if byte >> 4 == 0b1110 {
        3
    } else {
        4
    }
}

fn push_char_at(token: &mut String, line: &str, index: &mut usize) {
    let len = utf8_len(line.as_bytes()[*index]);
    token.push_str(&line[*index..*index + len]);
    *index += len;
}

/// PARITY: `_mask_simple_quotes` (blank inert quoted spans; keep `$(` /
/// backtick-bearing ones visible).
fn mask_simple_quotes(command: &str) -> String {
    let bytes = command.as_bytes();
    let mut out = String::with_capacity(command.len());
    let mut cursor = 0;
    while cursor < bytes.len() {
        let byte = bytes[cursor];
        if byte == b'\'' || byte == b'"' {
            let quote = byte;
            let mut end = cursor + 1;
            while end < bytes.len() {
                if bytes[end] == quote {
                    end += 1;
                    break;
                }
                if quote == b'"' && bytes[end] == b'\\' && end + 1 < bytes.len() {
                    end += 2;
                } else {
                    end += 1;
                }
            }
            let segment = &command[cursor..end];
            if !segment.ends_with(quote as char) {
                out.push_str(&command[cursor..]);
                break;
            }
            if quote == b'"' && (segment.contains("$(") || segment.contains('`')) {
                out.push_str(segment);
            } else {
                out.push(quote as char);
                out.push(quote as char);
            }
            cursor = end;
        } else if byte == b'`' {
            let mut end = cursor + 1;
            while end < bytes.len() {
                if bytes[end] == b'`' {
                    end += 1;
                    break;
                }
                if bytes[end] == b'\\' && end + 1 < bytes.len() {
                    end += 2;
                } else {
                    end += 1;
                }
            }
            out.push_str(&command[cursor..end]);
            cursor = end;
        } else {
            push_char_at(&mut out, command, &mut cursor);
        }
    }
    out
}

/// PARITY: one `_parse_heredoc_operator` result.
struct HeredocSpec {
    delimiter: String,
    strip_tabs: bool,
    quoted: bool,
    opener: usize,
}

/// PARITY: one `_scan_heredoc_command_unit` result.
struct CommandUnit {
    end: usize,
    specs: Vec<HeredocSpec>,
    unknown_operator: bool,
    operators: Vec<(usize, String)>,
}

/// PARITY: `_parse_heredoc_operator` (`(end, delimiter, strip_tabs, quoted)`
/// or `None`).
fn parse_heredoc_operator(command: &str, index: usize) -> Option<(usize, String, bool, bool)> {
    let bytes = command.as_bytes();
    if !command[index..].starts_with("<<") || command[index..].starts_with("<<<") {
        return None;
    }
    let strip_tabs = bytes.get(index + 2) == Some(&b'-');
    let mut cursor = index + if strip_tabs { 3 } else { 2 };
    while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'\t') {
        cursor += 1;
    }
    if cursor >= bytes.len() || matches!(bytes[cursor], b'\r' | b'\n') {
        return None;
    }
    let mut delimiter = String::new();
    let mut quoted = false;
    while cursor < bytes.len() {
        let byte = bytes[cursor];
        if byte.is_ascii_whitespace() || b";&|<>()".contains(&byte) {
            break;
        }
        if byte == b'$' {
            return None;
        }
        if byte == b'\\' {
            let next = bytes.get(cursor + 1)?;
            if matches!(*next, b'\r' | b'\n') {
                return None;
            }
            quoted = true;
            push_char_at(&mut delimiter, command, &mut cursor);
            continue;
        }
        if byte == b'\'' || byte == b'"' {
            quoted = true;
            let quote = byte;
            cursor += 1;
            loop {
                if cursor >= bytes.len() {
                    return None;
                }
                let current = bytes[cursor];
                if current == quote {
                    cursor += 1;
                    break;
                }
                if matches!(current, b'\r' | b'\n') {
                    return None;
                }
                if quote == b'"' && current == b'\\' {
                    if cursor + 1 >= bytes.len() {
                        return None;
                    }
                    if matches!(bytes[cursor + 1], b'$' | b'`' | b'"' | b'\\' | b'\n') {
                        cursor += 1;
                    }
                }
                push_char_at(&mut delimiter, command, &mut cursor);
            }
            continue;
        }
        push_char_at(&mut delimiter, command, &mut cursor);
    }
    if delimiter.is_empty() && !quoted {
        return None;
    }
    Some((cursor, delimiter, strip_tabs, quoted))
}

/// PARITY: `_scan_heredoc_command_unit`.
fn scan_heredoc_command_unit(command: &str, start: usize) -> CommandUnit {
    let bytes = command.as_bytes();
    let mut cursor = start;
    let mut quote: Option<u8> = None;
    let mut comment = false;
    let mut specs = Vec::new();
    let mut unknown_operator = false;
    let mut operators = Vec::new();
    while cursor < bytes.len() {
        let byte = bytes[cursor];
        if byte == b'\n' && (comment || quote.is_none()) {
            break;
        }
        let escaped = byte == b'\\' && quote != Some(b'\'') && !comment && cursor + 1 < bytes.len();
        if comment || quote.is_some() || escaped {
            if !escaped && Some(byte) == quote {
                quote = None;
            }
            if escaped {
                cursor += 1 + bytes.get(cursor + 1).map_or(1, |next| utf8_len(*next));
            } else {
                cursor += utf8_len(byte);
            }
        } else if matches!(byte, b'\'' | b'"' | b'`') {
            quote = Some(byte);
            cursor += 1;
        } else if byte == b'#'
            && (cursor == start
                || bytes[cursor - 1].is_ascii_whitespace()
                || b";&|()".contains(&bytes[cursor - 1]))
        {
            comment = true;
            cursor += 1;
        } else if command[cursor..].starts_with("<<<") {
            cursor += 3;
        } else if command[cursor..].starts_with("<<") {
            match parse_heredoc_operator(command, cursor) {
                Some((end, delimiter, strip_tabs, quoted)) => {
                    specs.push(HeredocSpec {
                        delimiter,
                        strip_tabs,
                        quoted,
                        opener: cursor,
                    });
                    cursor = end;
                }
                None => {
                    unknown_operator = true;
                    cursor += 2;
                }
            }
        } else if b";|&".contains(&byte) && !is_fd_redirect_ampersand(command, cursor) {
            let pair = &command[cursor..];
            let operator = if pair.starts_with("||")
                || pair.starts_with("|&")
                || pair.starts_with("&&")
            {
                &pair[..2]
            } else {
                &pair[..1]
            };
            operators.push((cursor, operator.to_owned()));
            cursor += operator.len();
        } else {
            cursor += utf8_len(byte);
        }
    }
    CommandUnit {
        end: cursor,
        specs,
        unknown_operator,
        operators,
    }
}

/// PARITY: `_is_fd_redirect_ampersand`.
fn is_fd_redirect_ampersand(command: &str, index: usize) -> bool {
    let bytes = command.as_bytes();
    let before = if index == 0 { 0 } else { bytes[index - 1] };
    let after = bytes.get(index + 1).copied().unwrap_or(0);
    before == b'<' || before == b'>' || after == b'>'
}

/// PARITY: `_find_heredoc_close` (position after an exact shell heredoc
/// terminator line).
fn find_heredoc_close(
    command: &str,
    body_start: usize,
    delimiter: &str,
    strip_tabs: bool,
) -> Option<usize> {
    let mut cursor = body_start;
    loop {
        let newline = command[cursor..].find('\n').map(|o| cursor + o);
        let after = newline.map_or(command.len(), |i| i + 1);
        let mut line = &command[cursor..after];
        if let Some(stripped) = line.strip_suffix('\n') {
            line = stripped;
        }
        if let Some(stripped) = line.strip_suffix('\r') {
            line = stripped;
        }
        let candidate = if strip_tabs {
            line.trim_start_matches('\t')
        } else {
            line
        };
        if candidate == delimiter.as_str() {
            return Some(after);
        }
        cursor = newline? + 1;
    }
}

/// PARITY: `_heredoc_feeds_only_inert_owner` (the owning simple command is
/// an allowlisted consumer and everything after it is `|`-piped to known
/// text filters).
fn feeds_only_inert_owner(
    command: &str,
    start: usize,
    end: usize,
    first_opener: usize,
    operators: &[(usize, String)],
    consumer_re: &Regex,
) -> bool {
    let before = operators
        .iter()
        .filter(|(i, _)| *i < first_opener)
        .map(|(i, op)| *i + op.len())
        .next_back();
    let after: Vec<&(usize, String)> =
        operators.iter().filter(|(i, _)| *i > first_opener).collect();
    if after
        .iter()
        .any(|(_, op)| op.as_str() != "|" && op.as_str() != "|&")
    {
        return false;
    }
    let mut bounds: Vec<usize> = after.iter().map(|(i, _)| *i).collect();
    bounds.push(end);
    let owner_text = &command[before.unwrap_or(start)..bounds[0]];
    if !consumer_re
        .is_match(&mask_simple_quotes(owner_text))
        .unwrap_or(false)
    {
        return false;
    }
    after.iter().enumerate().all(|(k, (i, op))| {
        let segment = &command[*i + op.len()..bounds[k + 1]];
        PIPE_FILTER_RE
            .is_match(&mask_simple_quotes(segment))
            .unwrap_or(false)
    })
}

/// PARITY: `_inert_heredoc_body_ranges` (`(start, end)` of every provably
/// inert body incl. its terminator line; empty when anything is unparsable).
fn inert_heredoc_body_ranges(command: &str, code_consumers: bool) -> Vec<(usize, usize)> {
    if !command.contains("<<") {
        return Vec::new();
    }
    let consumer: &Regex = if code_consumers {
        &INERT_CONSUMER_RE
    } else {
        &STRICT_CONSUMER_RE
    };
    let last_opener = command.rfind("<<").unwrap_or(0);
    let mut ranges = Vec::new();
    let mut command_start = 0;
    while command_start <= last_opener {
        let unit = scan_heredoc_command_unit(command, command_start);
        if unit.unknown_operator {
            return Vec::new();
        }
        if unit.specs.is_empty() {
            if unit.end >= command.len() {
                break;
            }
            command_start = unit.end + 1;
            continue;
        }
        if unit.end >= command.len() {
            return Vec::new();
        }
        let mut body_cursor = unit.end + 1;
        let mut body_ranges = Vec::new();
        let mut failed = false;
        for spec in &unit.specs {
            match find_heredoc_close(command, body_cursor, &spec.delimiter, spec.strip_tabs) {
                Some(close) => {
                    body_ranges.push((body_cursor, close));
                    body_cursor = close;
                }
                None => {
                    failed = true;
                    break;
                }
            }
        }
        if failed {
            return Vec::new();
        }
        let masked_opener = mask_simple_quotes(&command[command_start..unit.end]);
        let markers = ["$(", "`", "<(", ">(", "(", ")", "{", "}"];
        if unit.specs.iter().all(|s| s.quoted)
            && !markers.iter().any(|m| masked_opener.contains(*m))
            && feeds_only_inert_owner(
                command,
                command_start,
                unit.end,
                unit.specs[0].opener,
                &unit.operators,
                consumer,
            )
        {
            ranges.extend(body_ranges);
        }
        command_start = body_cursor;
    }
    ranges
}

/// PARITY: `mask_heredoc_bodies_for_shell_scan` (drop provably inert bodies
/// but keep their terminator lines, so an opener never pairs with a later
/// heredoc's terminator and hides the commands in between).
pub fn mask_heredoc_bodies_for_shell_scan(command: &str, code_consumers: bool) -> String {
    let mut bodies = Vec::new();
    for (start, end) in inert_heredoc_body_ranges(command, code_consumers) {
        let hi = end.saturating_sub(1).max(start);
        let cut = command[start..hi]
            .rfind('\n')
            .map(|o| start + o + 1)
            .unwrap_or(start)
            .max(start);
        bodies.push((start, cut));
    }
    let mut out = String::with_capacity(command.len());
    let mut previous = 0;
    for (start, end) in &bodies {
        out.push_str(&command[previous..*start]);
        previous = *end;
    }
    out.push_str(&command[previous..]);
    out
}

// ---------------------------------------------------------------------------
// Scan sources.
// ---------------------------------------------------------------------------

static CAT_WRITERS: Lazy<Mutex<HashMap<String, DownloadThenRunMatcher>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

/// PARITY: the cached `cat`-writer matcher for one shell dialect.
fn cat_matcher_for(shell_names_re: &str) -> DownloadThenRunMatcher {
    if let Some(hit) = CAT_WRITERS.lock().get(shell_names_re).cloned() {
        return hit;
    }
    let matcher = DownloadThenRunMatcher::with_writer(shell_names_re, r"\bcat\b");
    CAT_WRITERS
        .lock()
        .insert(shell_names_re.to_string(), matcher.clone());
    matcher
}

fn dedup_ordered(items: Vec<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// PARITY: `heredoc_scan_sources`.
///
/// Body-dropped copies, plus the raw command when a dropped `cat` body's file
/// runs later in it. The hardline and deny floors (`floors=true`) always take
/// the raw command as well.
pub fn heredoc_scan_sources(
    command: &str,
    shell_names_re: &str,
    floors: bool,
) -> Vec<String> {
    let data_dropped = mask_heredoc_bodies_for_shell_scan(command, false);
    if floors {
        let code_dropped = mask_heredoc_bodies_for_shell_scan(command, true);
        return dedup_ordered(vec![data_dropped, code_dropped, command.to_string()]);
    }
    let runs_written = data_dropped != command
        && cat_matcher_for(shell_names_re)
            .search(&data_dropped)
            .is_some();
    let code_dropped = mask_heredoc_bodies_for_shell_scan(command, true);
    let mut out = vec![data_dropped, code_dropped];
    if runs_written {
        out.push(command.to_string());
    }
    dedup_ordered(out)
}
