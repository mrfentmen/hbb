//! Git self-repo guard: block commands that rewrite the live checkout.
//!
//! PARITY: `approval/detection/self_repo_guard.py` @ a6d60ed (567 LOC,
//! ported 1:1 for observable behavior). The `tools/self_repo_guard.py` shim
//! (34 LOC) only forwards to this module, so there is nothing else to port.
//!
//! Detects shell commands (`git checkout/switch/rebase/merge/pull/restore/
//! clean/cherry-pick/revert/bisect/reset --hard/stash push/gh pr checkout/`
///! `git worktree remove|move` aimed at the running root, plus `cd`/`-C`/
///! `--work-tree`/inline-alias tracking, subshell scoping, heredoc bodies a
//! bare shell would execute, and `!`-shell git aliases) that would rewrite
//! the source checkout backing this process and mix module versions at
//! runtime.
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - `get_running_source_root` anchors at the Python `hermes_agent/compat`
//!   directory via `project_root_str()`; a Rust library has no such runtime
//!   anchor, so the root is the compile-time workspace root honoring a
//!   `HERMES_PROJECT_ROOT` environment override (same pattern as
//!   `hermes-gateway/src/code_skew.rs`). `detect_in_root` takes an explicit
//!   root, which is the equivalent of the upstream tests monkeypatching the
//!   root.
//! - `get_scratch_dir()` (block-message hint) creates `<home>/cache/scratch`
//!   and prunes it; here the path is computed from
//!   `hermes_constants::get_hermes_home()` without creating anything: a
//!   detection guard must stay read-only.
//! - The upstream shell scanners run under a `parser_budget` step cap and
//!   report budget trips as incomplete scans; this port walks the same state
//!   machine with no cap (inputs are bounded CLI strings, and the upstream
//!   guard itself applies no length ceiling). A pathological command costs
//!   linear time instead of tripping a budget.
//! - `_read_git_alias` shells out to `git config --get` with a 1 s deadline
//!   polled via `try_wait` (no `wait_timeout` dependency) instead of
//!   `subprocess.run(timeout=1)`; output and failure semantics match.
//! - Offsets are byte offsets (Rust `str` indexing); upstream uses char
//!   offsets. Identical for ASCII commands (every operator scanned here is
//!   ASCII); non-ASCII text never splits a multibyte sequence because
//!   non-ASCII bytes step as whole chars.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

// ── Tables ────────────────────────────────────────────────────────────────

/// `git` subcommands that always rewrite the checkout.
const WORKTREE_MUTATIONS: &[&str] = &[
    "checkout",
    "switch",
    "rebase",
    "merge",
    "pull",
    "restore",
    "clean",
    "cherry-pick",
    "revert",
    "bisect",
];
/// `git worktree` actions naming the victim as an argument.
const WORKTREE_TARGET_ACTIONS: &[&str] = &["move", "remove"];
/// `stash` actions that never touch the worktree (anything else pushes).
const STASH_SAFE_ACTIONS: &[&str] = &["list", "show", "create", "store", "drop", "clear"];
/// `reset` modes that rewrite the worktree (`--hard` abbreviations included).
const RESET_WORKTREE_MODES: &[&str] = &["--hard", "--merge", "--keep"];
/// Builtins needing no alias lookup (safe ones never reach the subprocess).
const KNOWN_GIT_BUILTINS: &[&str] = &[
    "add", "am", "apply", "blame", "branch", "bundle", "cat-file", "clean", "clone", "commit",
    "config", "describe", "diff", "fetch", "format-patch", "grep", "help", "init", "log",
    "ls-files", "ls-remote", "ls-tree", "maintenance", "mv", "notes", "push", "range-diff",
    "reflog", "remote", "repack", "replace", "reset", "restore", "rev-list", "rev-parse", "rm",
    "shortlog", "show", "show-ref", "stash", "status", "submodule", "tag", "worktree",
];
/// Shells whose `-c` payload (or bare stdin) is scanned as a script.
const SHELL_EXECUTABLES: &[&str] = &["bash", "dash", "ksh", "sh", "zsh"];
/// Max alias/shell nesting before giving up (fail-closed safe side).
const MAX_RECURSION: usize = 4;
/// `git` global options consuming the next argument.
const GIT_GLOBAL_OPTIONS_WITH_ARG: &[&str] =
    &["-C", "-c", "--work-tree", "--git-dir", "--namespace", "--exec-path"];
/// `if/then/...` words that start a new command after a command start.
const SHELL_COMMAND_TRANSITIONS: &[&str] =
    &["if", "then", "else", "elif", "do", "while", "until", "!", "coproc"];

/// Options of each wrapper executable that consume the next argument.
fn wrapper_options_with_arg(name: &str) -> Option<&'static [&'static str]> {
    match name {
        "sudo" => Some(&[
            "-C", "--chdir", "-c", "--close-from", "-g", "--group", "-h", "--host", "-p",
            "--prompt", "-R", "--chroot", "-T", "--command-timeout", "-u", "--user",
        ]),
        "env" => Some(&[
            "-a", "--argv0", "-C", "--chdir", "-S", "--split-string", "-u", "--unset",
        ]),
        "command" | "builtin" | "nohup" | "setsid" => Some(&[]),
        "exec" => Some(&["-a"]),
        "nice" => Some(&["-n", "--adjustment"]),
        "time" => Some(&["-f", "--format", "-o", "--output"]),
        _ => None,
    }
}

// ── Public surface ────────────────────────────────────────────────────────

/// Compile-time workspace root, honoring `HERMES_PROJECT_ROOT`.
fn project_root() -> PathBuf {
    if let Some(root) = std::env::var_os("HERMES_PROJECT_ROOT") {
        if !root.is_empty() {
            return PathBuf::from(root);
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// The source checkout backing this process, if there is one.
///
/// PARITY: `get_running_source_root` — upstream anchors at
/// `project_root_str()`; see module docs for the anchor divergence.
pub fn get_running_source_root() -> Option<PathBuf> {
    let root = project_root();
    if root.join(".git").exists() {
        Some(canonicalize_lossy(&root))
    } else {
        None
    }
}

/// Windows-only guard: NTFS locks loaded files, so rewriting the live
/// checkout can corrupt the running process. POSIX keeps the old inode.
pub fn guard_active() -> bool {
    cfg!(windows)
}

/// -> (blocked, message): whether `command` would rewrite the live checkout.
///
/// `source_root = None` falls back to [`get_running_source_root`]; use
/// [`detect_in_root`] with an explicit root (or `None` for the packaged,
/// inert install) in tests.
pub fn detect_self_repo_git_mutation(
    command: &str,
    cwd: Option<&str>,
    source_root: Option<&Path>,
) -> (bool, Option<String>) {
    let root = match source_root {
        Some(root) => Some(root.to_path_buf()),
        None => get_running_source_root(),
    };
    detect_in_root(command, cwd, root.as_deref())
}

/// Test seam / explicit-root entry: `None` root is the packaged install and
/// is always inert, exactly like upstream's `root is None` early return.
pub fn detect_in_root(
    command: &str,
    cwd: Option<&str>,
    root: Option<&Path>,
) -> (bool, Option<String>) {
    let Some(root) = root else {
        return (false, None);
    };
    if command.is_empty() {
        return (false, None);
    }
    let root = resolve_str(&root.to_string_lossy(), Path::new("/"));
    let cwd_path = resolve_str(cwd.unwrap_or("/"), Path::new("/"));
    match find_mutation(command, &cwd_path, &root, 0) {
        Some(operation) => {
            let message = block_message(&operation, &root);
            (true, Some(message))
        }
        None => (false, None),
    }
}

/// Block message steering agents to a disk-backed scratch clone.
pub fn block_message(operation: &str, root: &Path) -> String {
    let scratch = hermes_constants::get_hermes_home()
        .join("cache")
        .join("scratch");
    format!(
        "Blocked: `{operation}` would rewrite Hermes's live source checkout \
        ({}) and can mix module versions in this running process. \
        Use a separate worktree or a shared clone on real disk, e.g. \
        `git clone --shared {} {}/<task>` — avoid /tmp for \
        clones that install node/python deps: /tmp is usually RAM-backed tmpfs and a few \
        dependency installs can fill it and ENOSPC other work. Delete the clone when the branch \
        is pushed. To change this checkout, stop Hermes, run the command externally, then restart \
        Hermes.",
        root.display(),
        root.display(),
        scratch.display(),
    )
}

// ── Paths ─────────────────────────────────────────────────────────────────

fn canonicalize_lossy(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Expand a leading `~` against the process home (POSIX `HOME`, Windows
/// `USERPROFILE` fallback), mirroring `os.path.expanduser` for the
/// `~`/`~/...` spellings the tests use.
fn expand_home(path_str: &str) -> String {
    if path_str == "~" || path_str.starts_with("~/") || path_str.starts_with("~\\") {
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_default();
        if !home.is_empty() {
            return format!("{home}{}", &path_str[1..]);
        }
    }
    path_str.to_string()
}

fn resolve_str(path_str: &str, base: &Path) -> PathBuf {
    let expanded = expand_home(path_str);
    let joined = base.join(Path::new(&expanded));
    canonicalize_lossy(&joined)
}

fn is_within(path: &Path, root: &Path) -> bool {
    path == root || path.starts_with(root)
}

fn executable_name(value: &str) -> String {
    let slash_fixed = value.replace('\\', "/");
    let base = slash_fixed.rsplit('/').next().unwrap_or(&slash_fixed);
    base.strip_suffix(".exe").unwrap_or(base).to_lowercase()
}

// ── Shell lexer (port of parser_budget._scan_shell + ansi_c comment test) ─

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScanKind {
    Char,
    Esc,
    Quote,
    Subst,
    Comment,
}

#[derive(Debug, Clone)]
struct ScanEvent {
    kind: ScanKind,
    start: usize,
    /// `None` only for an unterminated substitution with `stop_unterminated`.
    end: Option<usize>,
    quote: Option<char>,
}

fn is_shell_comment_start(command: &str, index: usize) -> bool {
    let bytes = command.as_bytes();
    if bytes.get(index) != Some(&b'#') {
        return false;
    }
    if index == 0 {
        return true;
    }
    let prev = bytes[index - 1];
    if !(prev.is_ascii_whitespace() || b";&|()<>".contains(&prev)) {
        return false;
    }
    let mut backslashes = 0;
    let mut j = index - 1;
    while j > 0 && bytes[j - 1] == b'\\' {
        backslashes += 1;
        j -= 1;
    }
    backslashes % 2 == 0
}

fn char_len_at(text: &str, index: usize) -> usize {
    text[index..].chars().next().map(|c| c.len_utf8()).unwrap_or(1)
}

fn scan_backtick_end(text: &str, start: usize, end: usize, naive: bool) -> Option<usize> {
    let bytes = text.as_bytes();
    if naive {
        let mut i = start + 1;
        while i < end {
            if bytes[i] == b'`' {
                return Some(i + 1);
            }
            i += char_len_at(text, i);
        }
        return None;
    }
    let mut i = start + 1;
    while i < end {
        if bytes[i] == b'\\' && i + 1 < end {
            i += 1 + char_len_at(text, i + 1);
        } else if bytes[i] == b'`' {
            return Some(i + 1);
        } else {
            i += char_len_at(text, i);
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn scan_shell(
    text: &str,
    start: usize,
    end: usize,
    subst_u: bool,
    subst_q: bool,
    brace: bool,
    stop_unterminated: bool,
    naive_backtick: bool,
    comments: bool,
) -> Vec<ScanEvent> {
    let bytes = text.as_bytes();
    let mut events = Vec::new();
    let mut quote: Option<char> = None;
    let mut i = start;
    while i < end {
        let byte = bytes[i];
        let ch_len = char_len_at(text, i);
        // Comment spans (no quote interpretation inside).
        if comments && quote.is_none() && is_shell_comment_start(text, i) {
            let mut j = i;
            while j < end && bytes[j] != b'\n' {
                j += char_len_at(text, j);
            }
            events.push(ScanEvent {
                kind: ScanKind::Comment,
                start: i,
                end: Some(j),
                quote,
            });
            i = j;
            continue;
        }
        if quote != Some('\'') && byte == b'\\' && i + 1 < end {
            let j = i + 1 + char_len_at(text, i + 1);
            events.push(ScanEvent {
                kind: ScanKind::Esc,
                start: i,
                end: Some(j),
                quote,
            });
            i = j;
            continue;
        }
        let is_quote_char = byte == b'\'' || byte == b'"';
        if Some(byte as char) == quote || (quote.is_none() && is_quote_char) {
            events.push(ScanEvent {
                kind: ScanKind::Quote,
                start: i,
                end: Some(i + 1),
                quote,
            });
            quote = if quote.is_some() {
                None
            } else {
                Some(byte as char)
            };
            i += 1;
            continue;
        }
        let subst_here = quote.map_or(subst_u, |q| q == '"' && subst_q);
        if quote != Some('\'')
            && subst_here
            && (byte == b'`'
                || text[i..].starts_with("$(")
                || (brace && quote.is_none() && text[i..].starts_with("${")))
        {
            let close = if byte == b'`' {
                scan_backtick_end(text, i, end, naive_backtick)
            } else if text[i..].starts_with("$(") {
                scan_dollar_paren_end(text, i, end)
            } else {
                match text[i + 2..end].find('}') {
                    Some(pos) => Some(i + 2 + pos + 1),
                    None => None,
                }
            };
            if let Some(close) = close {
                events.push(ScanEvent {
                    kind: ScanKind::Subst,
                    start: i,
                    end: Some(close),
                    quote,
                });
                i = close;
                continue;
            }
            if stop_unterminated {
                events.push(ScanEvent {
                    kind: ScanKind::Subst,
                    start: i,
                    end: None,
                    quote,
                });
                return events;
            }
        }
        events.push(ScanEvent {
            kind: ScanKind::Char,
            start: i,
            end: Some(i + ch_len),
            quote,
        });
        i += ch_len;
    }
    events
}

fn scan_dollar_paren_end(text: &str, start: usize, end: usize) -> Option<usize> {
    let mut depth = 1;
    for event in scan_shell(text, start + 2, end, false, false, false, false, false, false) {
        if event.kind == ScanKind::Char && event.quote.is_none() {
            let i = event.start;
            if text[i..].starts_with("$(") {
                depth += 1;
            } else if text.as_bytes()[i] == b')' {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
        }
    }
    None
}

// ── Shell words ───────────────────────────────────────────────────────────

fn skip_shell_whitespace(command: &str, mut pos: usize) -> usize {
    let bytes = command.as_bytes();
    while pos < bytes.len()
        && (bytes[pos].is_ascii_whitespace() || command[pos..].starts_with(char::is_whitespace))
    {
        pos += char_len_at(command, pos);
    }
    pos
}

/// Read one shell word without executing expansions.
fn read_shell_word(command: &str, pos: usize) -> (usize, usize, String) {
    let start = skip_shell_whitespace(command, pos);
    let mut end = start;
    for event in scan_shell(command, start, command.len(), true, false, true, false, false, false)
    {
        let j = event.end.unwrap_or(command.len());
        if event.kind == ScanKind::Char
            && event.quote.is_none()
            && {
                let b = command.as_bytes()[event.start];
                b.is_ascii_whitespace() || b";&|<>()".contains(&b)
            }
        {
            break;
        }
        end = j;
    }
    (start, end, command[start..end].to_string())
}

fn simple_literal_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9_./:@%+=,-]+$").expect("literal regex"))
}

/// Minimal POSIX `shlex.split` for the tiny `echo`/`printf` literal pass.
fn shlex_split_posix(s: &str) -> Result<Vec<String>, ()> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut quote: Option<char> = None;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else if q == '"' && c == '\\' {
                match chars.peek() {
                    Some(&next) if "$`\"\\\n".contains(next) => {
                        chars.next();
                        if next != '\n' {
                            current.push(next);
                        }
                        in_word = true;
                    }
                    _ => {
                        current.push(c);
                        in_word = true;
                    }
                }
            } else {
                current.push(c);
                in_word = true;
            }
            continue;
        }
        match c {
            '\'' | '"' => {
                quote = Some(c);
                in_word = true;
            }
            '\\' => match chars.next() {
                Some(next) => {
                    if next == '\n' {
                        in_word = in_word;
                    } else {
                        current.push(next);
                    }
                    in_word = true;
                }
                None => {
                    current.push('\\');
                    in_word = true;
                }
            },
            c if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut current));
                    in_word = false;
                }
            }
            _ => {
                current.push(c);
                in_word = true;
            }
        }
    }
    if quote.is_some() {
        return Err(());
    }
    if in_word {
        words.push(current);
    }
    Ok(words)
}

fn literal_command_substitution_output(script: &str) -> Option<String> {
    let tokens = shlex_split_posix(script).unwrap_or_default();
    if tokens.is_empty() {
        return None;
    }
    let (command, mut args) = (tokens[0].to_lowercase(), tokens[1..].to_vec());
    if command == "echo" {
        while args.first().is_some_and(|a| {
            a.starts_with('-') && a.len() > 1 && a[1..].chars().all(|c| "nEe".contains(c))
        }) {
            args.remove(0);
        }
    } else if command != "printf" {
        return None;
    }
    if command == "printf" && args.len() == 2 && args[0] == "%s" {
        args.remove(0);
    } else if !(args.len() == 1) {
        return None;
    }
    let literal = args.into_iter().next()?;
    if simple_literal_re().is_match(&literal) {
        Some(literal)
    } else {
        None
    }
}

fn replace_simple_command_substitutions(word: &str) -> String {
    let mut out = String::new();
    let bytes = word.as_bytes();
    let mut i = 0;
    while i < word.len() {
        let dollar_paren = word[i..].starts_with("$(");
        let backtick = bytes[i] == b'`';
        if !dollar_paren && !backtick {
            let len = char_len_at(word, i);
            out.push_str(&word[i..i + len]);
            i += len;
            continue;
        }
        let close = if dollar_paren {
            scan_dollar_paren_end(word, i, word.len())
        } else {
            scan_backtick_end(word, i, word.len(), false)
        };
        let replacement = match close {
            Some(close) => {
                let inner_start = if dollar_paren { i + 2 } else { i + 1 };
                let inner_end = close - 1;
                literal_command_substitution_output(&word[inner_start..inner_end])
            }
            None => None,
        };
        match (replacement, close) {
            (Some(text), Some(close)) => {
                out.push_str(&text);
                i = close;
            }
            _ => {
                let len = char_len_at(word, i);
                out.push_str(&word[i..i + len]);
                i += len;
            }
        }
    }
    out
}

fn param_replacement_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\$\{[^}/\s]+/[^}/]*/([^}]*)\}").expect("param replacement regex")
    })
}

fn param_default_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\$\{[^}:}\s]+:-([^}]*)\}").expect("param default regex")
    })
}

fn replace_simple_shell_expansions(word: &str) -> String {
    let word = replace_simple_command_substitutions(word);
    let word = param_replacement_re().replace_all(&word, "$1").into_owned();
    param_default_re().replace_all(&word, "$1").into_owned()
}

fn strip_shell_word_syntax(word: &str) -> String {
    let mut out = String::new();
    for event in scan_shell(word, 0, word.len(), false, false, false, false, false, false) {
        let j = event.end.unwrap_or(word.len());
        match event.kind {
            ScanKind::Quote => {}
            ScanKind::Esc => {
                if let Some(next) = word[event.start + 1..j].chars().next() {
                    out.push(next);
                }
            }
            _ => {
                if let Some(first) = word[event.start..j].chars().next() {
                    out.push(first);
                }
            }
        }
    }
    out
}

fn brace_alternation_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\{([A-Za-z0-9_./:%@+=^-]+(?:,[A-Za-z0-9_./:%@+=^-]+)+)\}$")
            .expect("brace regex")
    })
}

/// Approximate how shell syntax can spell a command word.
fn deobfuscate_shell_word(word: &str) -> String {
    if let Some(caps) = brace_alternation_re().captures(word) {
        return caps[1].replace(',', " ");
    }
    let mut current = word.to_string();
    for _ in 0..2 {
        let previous = current.clone();
        current = strip_shell_word_syntax(&replace_simple_shell_expansions(&current));
        if current == previous {
            break;
        }
    }
    current
}

/// Deobfuscated words of the simple command at `start` (max 64).
fn shell_words_at(command: &str, start: usize) -> Vec<String> {
    let mut words = Vec::new();
    let mut cursor = start;
    for _ in 0..64 {
        let (word_start, word_end, raw_word) = read_shell_word(command, cursor);
        if word_start == word_end
            || (!words.is_empty() && command[cursor..word_start].contains('\n'))
            || is_shell_comment_start(command, word_start)
            || (raw_word.chars().all(|c| c.is_ascii_digit())
                && !raw_word.is_empty()
                && matches!(command[word_end..].chars().next(), Some('<' | '>')))
        {
            break;
        }
        words.push(deobfuscate_shell_word(&raw_word));
        cursor = word_end;
    }
    words
}

// ── Command shape ─────────────────────────────────────────────────────────

/// Index of the first positional at/after `start` (`--` ends options).
fn consume_options(words: &[String], mut index: usize, options_with_arg: &[&str]) -> usize {
    while index < words.len() && words[index].starts_with('-') && words[index] != "-" {
        if words[index] == "--" {
            return index + 1;
        }
        if !words[index].contains('=') && options_with_arg.contains(&words[index].as_str()) {
            index += 2;
        } else {
            index += 1;
        }
    }
    index
}

fn assignment_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)^[A-Za-z_][A-Za-z0-9_]*=.*$").expect("assignment regex"))
}

/// Split leading `VAR=value` assignments and wrappers -> (env, exe, args).
fn command_parts(words: &[String]) -> (HashMap<String, String>, Option<String>, Vec<String>) {
    let mut env = HashMap::new();
    let mut index = 0;
    while index < words.len() {
        if assignment_re().is_match(&words[index]) {
            let (name, value) = words[index].split_once('=').unwrap_or((&words[index], ""));
            env.insert(name.to_string(), value.to_string());
            index += 1;
            continue;
        }
        let executable = executable_name(&words[index]);
        let wrapper_options = wrapper_options_with_arg(&executable);
        match wrapper_options {
            None => {
                return (
                    env,
                    Some(words[index].clone()),
                    words[index + 1..].to_vec(),
                );
            }
            Some(options) => {
                if executable == "command"
                    && matches!(
                        words.get(index + 1).map(String::as_str),
                        Some("-v" | "-V")
                    )
                {
                    break;
                }
                index = consume_options(words, index + 1, options);
            }
        }
    }
    (env, None, Vec::new())
}

#[derive(Debug, Clone)]
struct ShellContext {
    kind: String,
    opener: i32,
    quote: Option<char>,
}

/// Map each command start to its enclosing `(`/`$(`/backtick openers.
fn scope_keys(command: &str, starts: &[usize]) -> HashMap<usize, Vec<i32>> {
    let bytes = command.as_bytes();
    let mut contexts = vec![ShellContext {
        kind: "root".to_string(),
        opener: -1,
        quote: None,
    }];
    let mut scopes: HashMap<usize, Vec<i32>> = HashMap::new();
    let mut cursor = 0;
    let mut ordered: Vec<usize> = starts.to_vec();
    ordered.sort_unstable();
    ordered.dedup();
    for start in ordered {
        while cursor < start.min(command.len()) {
            if !command.is_char_boundary(cursor) {
                cursor += 1;
                continue;
            }
            let quote = contexts.last().and_then(|c| c.quote);
            let byte = bytes[cursor];
            let closes = quote.is_none() && contexts.len() > 1;
            if quote.is_some() && Some(byte as char) == quote {
                if let Some(top) = contexts.last_mut() {
                    top.quote = None;
                }
            } else if quote == Some('\'') {
                // No escapes or substitutions inside single quotes.
            } else if byte == b'\\' && cursor + 1 < start {
                cursor += 1;
            } else if quote.is_none() && (byte == b'\'' || byte == b'"') {
                if let Some(top) = contexts.last_mut() {
                    top.quote = Some(byte as char);
                }
            } else if command[cursor..].starts_with("$(") {
                contexts.push(ShellContext {
                    kind: "$(".to_string(),
                    opener: cursor as i32,
                    quote: None,
                });
                cursor += 1;
            } else if quote.is_none() && byte == b'(' {
                contexts.push(ShellContext {
                    kind: "(".to_string(),
                    opener: cursor as i32,
                    quote: None,
                });
            } else if (byte == b')' && closes && {
                let kind = contexts.last().map(|c| c.kind.as_str()).unwrap_or("");
                kind == "(" || kind == "$("
            }) || (byte == b'`' && closes
                && contexts.last().map(|c| c.kind.as_str()).unwrap_or("") == "`")
            {
                contexts.pop();
            } else if byte == b'`' {
                contexts.push(ShellContext {
                    kind: "`".to_string(),
                    opener: cursor as i32,
                    quote: None,
                });
            }
            cursor += 1;
        }
        scopes.insert(
            start,
            contexts[1..].iter().map(|item| item.opener).collect(),
        );
    }
    scopes
}

/// The list/grouping operator (or newline) before a command start.
fn operator_before(command: &str, start: usize) -> Option<String> {
    let head = command[..start.min(command.len())].trim_end();
    for tail in [
        head.get(head.len().saturating_sub(2)..).unwrap_or(""),
        head.get(head.len().saturating_sub(1)..).unwrap_or(""),
    ] {
        if ["&&", "||", ";", "|", "&", "(", "{"].contains(&tail) {
            return Some(tail.to_string());
        }
    }
    if command[head.len()..start.min(command.len())].contains('\n') {
        return Some("\n".to_string());
    }
    None
}

/// Directory a `cd`/`pushd` would land in (existing dirs only).
fn cd_target(executable: &str, args: &[String], cwd: &Path) -> Option<PathBuf> {
    if !["cd", "pushd"].contains(&executable_name(executable).as_str()) {
        return None;
    }
    let index = consume_options(args, 0, &[]);
    if index >= args.len() || args[index] == "-" {
        return None;
    }
    let target = resolve_str(&args[index], cwd);
    if target.is_dir() {
        Some(target)
    } else {
        None
    }
}

fn bash_short_option_letters() -> &'static HashSet<char> {
    static SET: OnceLock<HashSet<char>> = OnceLock::new();
    SET.get_or_init(|| "ilrsDcabefhkmnptuvxBCEHPTOo".chars().collect())
}

/// Bash `-c` payload under its real option grammar.
fn bash_exec_payload(args: &[String]) -> (bool, Option<String>) {
    let mut index = 0;
    while index < args.len() {
        let token = &args[index];
        if token == "--" || !(token.starts_with('-') || token.starts_with('+')) {
            break;
        }
        if ["-O", "+O", "-o", "+o", "--init-file", "--rcfile"].contains(&token.as_str()) {
            index += 2;
            continue;
        }
        let chars: String = token.chars().skip(1).collect();
        if token.starts_with("--") || !chars.chars().all(|c| bash_short_option_letters().contains(&c))
        {
            index += 1;
            continue;
        }
        let consumed_option_arg = usize::from(chars.contains('O') || chars.contains('o'));
        if chars.contains('c') {
            let payload_index = index + 1 + consumed_option_arg;
            return (true, args.get(payload_index).cloned());
        }
        index += 1 + consumed_option_arg;
    }
    (false, None)
}

/// Script string owned by a shell's `-c`, if present.
fn shell_script_arg(args: &[String]) -> Option<String> {
    let (has_c, payload) = bash_exec_payload(args);
    if has_c {
        return payload;
    }
    for (index, arg) in args.iter().enumerate() {
        if arg == "--" || !arg.starts_with('-') {
            return None;
        }
        if arg.chars().skip(1).any(|c| c == 'c') {
            return args.get(index + 1).cloned();
        }
    }
    None
}

/// A bare shell (no `-c`, no script operand) executes whatever is on stdin.
fn executes_heredoc_body(words: &[String]) -> bool {
    let (_, executable, args) = command_parts(words);
    match executable {
        Some(executable) => {
            SHELL_EXECUTABLES.contains(&executable_name(&executable).as_str())
                && shell_script_arg(&args).is_none()
                && !args.iter().any(|arg| !arg.starts_with('-') && !arg.is_empty())
        }
        None => false,
    }
}

// ── Heredocs ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
struct Heredoc {
    delimiter: String,
    strip_tabs: bool,
    opener: usize,
    body: Vec<String>,
}

/// `{`/`}` at `index` is a brace-group delimiter, not `${x}`/`a{b,c}`.
fn group_token(masked: &str, index: usize) -> bool {
    let bytes = masked.as_bytes();
    let before = if index > 0 { bytes[index - 1] as char } else { ' ' };
    let after = bytes
        .get(index + 1)
        .map(|b| *b as char)
        .unwrap_or(' ');
    (before.is_whitespace() || "(;&|".contains(before))
        && (after.is_whitespace() || ";)|&".contains(after))
}

/// Offset where the heredoc pipeline ends: first `;`/`&&`/`||`/`&` or bare
/// newline at top level (a newline right after `|` continues it).
fn pipeline_end(masked: &str, opener: usize) -> usize {
    let bytes = masked.as_bytes();
    let mut depth: i32 = 0;
    let mut level: Option<i32> = None;
    let mut after_pipe = false;
    let mut backtick = false;
    for event in scan_shell(masked, 0, masked.len(), false, false, false, false, false, true) {
        let index = event.start;
        let end = event.end.unwrap_or(masked.len());
        if level.is_none() && index >= opener {
            level = Some(depth);
        }
        if event.kind == ScanKind::Comment {
            continue;
        }
        if event.kind != ScanKind::Char || event.quote.is_some() {
            after_pipe = false;
            continue;
        }
        let char = bytes[index] as char;
        if char.is_whitespace() {
            if char == '\n' && level == Some(0) && depth == 0 && !after_pipe {
                return index;
            }
            continue;
        }
        if ";|&".contains(char) {
            if char == '&'
                && (index > 0 && "<>".contains(bytes[index - 1] as char)
                    || masked[index..].starts_with("&>"))
            {
                continue;
            }
            if char == '|' && !masked[index..].starts_with("||") {
                after_pipe = true;
            } else if level == Some(0)
                && depth == 0
                && (index == 0 || bytes[index - 1] as char != '|')
            {
                return index;
            }
            continue;
        }
        after_pipe = false;
        if char == '`' {
            depth += if backtick { -1 } else { 1 };
            backtick = !backtick;
        } else if char == '(' || (char == '{' && group_token(masked, index)) {
            depth += 1;
        } else if char == ')' || (char == '}' && group_token(masked, index)) {
            depth -= 1;
            if let Some(level_value) = level {
                if depth < level_value {
                    let rest = masked[end..].trim_start_matches([' ', '\t']);
                    if !rest.starts_with('|') || rest.starts_with("||") {
                        return index;
                    }
                    level = Some(depth);
                }
            }
        }
    }
    masked.len()
}

/// Whether a bare shell reads the heredoc body: the owning command or
/// anything downstream in its pipeline.
fn shell_consumes_heredoc(
    masked: &str,
    starts: &[usize],
    scopes: &HashMap<usize, Vec<i32>>,
    opener: usize,
) -> bool {
    let scope = scopes.get(&opener).cloned().unwrap_or_default();
    let owner = starts
        .iter()
        .filter(|start| **start <= opener && scopes.get(*start).cloned().unwrap_or_default() == scope)
        .max()
        .copied();
    let end = pipeline_end(masked, opener);
    let mut candidates = Vec::new();
    if let Some(owner) = owner {
        candidates.push(owner);
    }
    candidates.extend(starts.iter().filter(|s| opener < **s && **s < end).copied());
    candidates.iter().any(|start| {
        executes_heredoc_body(&shell_words_at(masked, *start))
    })
}

/// Heredoc openers on one command line, with their `<<` offsets.
fn heredoc_specs(line: &str, base_offset: usize) -> Vec<Heredoc> {
    let bytes = line.as_bytes();
    let mut specs = Vec::new();
    let mut quote: Option<u8> = None;
    let mut index = 0;
    while index < bytes.len() {
        if !line.is_char_boundary(index) {
            index += 1;
            continue;
        }
        let byte = bytes[index];
        if let Some(q) = quote {
            if byte == b'\\' && q == b'"' && index + 1 < bytes.len() {
                index += 1;
            } else if byte == q {
                quote = None;
            }
        } else if byte == b'\'' || byte == b'"' {
            quote = Some(byte);
        }
        if quote.is_some()
            || !line[index..].starts_with("<<")
            || line[index..].starts_with("<<<")
        {
            index += 1;
            continue;
        }
        match parse_heredoc_opener(line, index) {
            Some((delimiter, strip_tabs, end)) => {
                let opener = index;
                index = end;
                if !delimiter.is_empty() {
                    specs.push(Heredoc {
                        delimiter,
                        strip_tabs,
                        opener: opener + base_offset,
                        body: Vec::new(),
                    });
                }
            }
            None => break,
        }
    }
    specs
}

/// Parse `<<[-][spaces](quoted|bare)` at `index` -> (delimiter, dash, end).
fn parse_heredoc_opener(line: &str, index: usize) -> Option<(String, bool, usize)> {
    let bytes = line.as_bytes();
    let mut i = index + 2;
    let dash = if bytes.get(i) == Some(&b'-') {
        i += 1;
        true
    } else {
        false
    };
    while matches!(bytes.get(i), Some(b' ') | Some(b'\t')) {
        i += 1;
    }
    match bytes.get(i) {
        Some(b'\'') | Some(b'"') => {
            let q = bytes[i];
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != q {
                if q == b'"' && bytes[j] == b'\\' {
                    j += 1;
                }
                j += 1;
            }
            if j >= bytes.len() {
                return None;
            }
            Some((line[i + 1..j].to_string(), dash, j + 1))
        }
        Some(b) if !b" \t\n\r;|&<>".contains(b) => {
            let mut j = i;
            while j < bytes.len() && !b" \t\n\r;|&<>".contains(&bytes[j]) {
                j += 1;
            }
            Some((line[i..j].to_string(), dash, j))
        }
        _ => Some((String::new(), dash, i)),
    }
}

/// Physical line plus every `\<newline>`-joined line -> (line, next).
fn join_continued_line(lines: &[String], mut index: usize) -> (String, usize) {
    let mut line = lines[index].clone();
    index += 1;
    while index < lines.len() {
        let stripped = line.trim_end_matches(['\r', '\n']);
        let newline = &line[stripped.len()..];
        if newline.is_empty() || (stripped.len() - stripped.trim_end_matches('\\').len()) % 2 == 0 {
            break;
        }
        let padding = " ".repeat(1 + newline.len());
        line = format!("{}{}{}", &stripped[..stripped.len() - 1], padding, lines[index]);
        index += 1;
    }
    (line, index)
}

/// Blank heredoc bodies -> (masked command, heredocs with bodies).
fn mask_heredocs(command: &str) -> (String, Vec<Heredoc>) {
    let mut lines: Vec<String> = Vec::new();
    let mut rest = command;
    while let Some(pos) = rest.find('\n') {
        lines.push(rest[..pos + 1].to_string());
        rest = &rest[pos + 1..];
    }
    lines.push(rest.to_string());
    let mut output = String::new();
    let mut offset = 0;
    let mut pending: Vec<Heredoc> = Vec::new();
    let mut finished: Vec<Heredoc> = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        if pending.is_empty() {
            let (line, next) = join_continued_line(&lines, index);
            index = next;
            for spec in heredoc_specs(&line, offset) {
                pending.push(spec);
            }
            offset += line.len();
            output.push_str(&line);
            continue;
        }
        let line = lines[index].clone();
        index += 1;
        let candidate = line.trim_end_matches(['\r', '\n']).to_string();
        let current = &pending[0];
        let matches = if current.strip_tabs {
            candidate.trim_start_matches('\t') == current.delimiter
        } else {
            candidate == current.delimiter
        };
        if matches {
            finished.push(pending.remove(0));
        } else {
            pending[0].body.push(line.clone());
        }
        output.push_str(
            &line
                .chars()
                .map(|c| if c == '\r' || c == '\n' { c } else { ' ' })
                .collect::<String>(),
        );
        offset += line.len();
    }
    finished.extend(pending);
    (output, finished)
}

// ── Git inspection ────────────────────────────────────────────────────────

/// Record an inline `-c alias.<name>=<value>` git config override.
fn record_alias(config: &str, aliases: &mut HashMap<String, String>) {
    if let Some((key, value)) = config.split_once('=') {
        if key.to_lowercase().starts_with("alias.") {
            aliases.insert(key[6..].to_lowercase(), value.to_string());
        }
    }
}

/// Parse git global options -> (target dir, subcommand, sub args, aliases).
fn git_target_and_subcommand(
    args: &[String],
    current_dir: &Path,
    env: &HashMap<String, String>,
) -> (PathBuf, Option<String>, Vec<String>, HashMap<String, String>) {
    let mut target = current_dir.to_path_buf();
    let mut work_tree: Option<String> = None;
    let mut aliases: HashMap<String, String> = HashMap::new();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--" {
            index += 1;
            break;
        }
        if !arg.starts_with('-') {
            break;
        }
        let (option, value): (String, Option<String>) = if GIT_GLOBAL_OPTIONS_WITH_ARG
            .contains(&arg.as_str())
        {
            let value = args.get(index + 1).cloned();
            index += 2;
            (arg.clone(), value)
        } else {
            let mut found: Option<(String, String)> = None;
            for prefix in ["--work-tree=", "-C", "-c"] {
                if arg.starts_with(prefix) && arg.len() > prefix.len() {
                    found = Some((prefix.to_string(), arg[prefix.len()..].to_string()));
                    break;
                }
            }
            index += 1;
            match found {
                Some((option, value)) => (option, Some(value)),
                None => continue,
            }
        };
        if option == "-C" {
            if let Some(value) = value {
                target = resolve_str(&value, &target);
            }
        } else if option.starts_with("--work-tree") {
            if let Some(value) = value {
                work_tree = Some(value);
            }
        } else if option == "-c" {
            if let Some(value) = value {
                record_alias(&value, &mut aliases);
            }
        }
    }
    let explicit_work_tree = work_tree.or_else(|| env.get("GIT_WORK_TREE").cloned());
    if let Some(work_tree) = explicit_work_tree {
        target = resolve_str(&work_tree, &target);
    }
    let subcommand = args.get(index).map(|s| s.to_lowercase());
    let sub_args = if index + 1 <= args.len() {
        args[index + 1..].to_vec()
    } else {
        Vec::new()
    };
    (target, subcommand, sub_args, aliases)
}

/// `--long` present, or `letter` inside a dash-prefixed arg.
fn has_flag(args: &[String], long: &str, letter: char, short_only: bool) -> bool {
    args.iter().any(|arg| {
        arg == long
            || (arg.starts_with('-')
                && arg[1..].contains(letter)
                && !(short_only && arg.starts_with("--")))
    })
}

/// Whether `reset --hard` style abbreviation matches (`--h`..`--hard`).
fn is_reset_hard_mode(arg: &str) -> bool {
    if !arg.starts_with("--h") {
        return false;
    }
    "--hard".starts_with(arg.as_str())
}

fn mutates_worktree(subcommand: &str, args: &[String]) -> bool {
    match subcommand {
        reset if reset == "reset" => args
            .iter()
            .any(|arg| RESET_WORKTREE_MODES.contains(&arg.as_str()) || is_reset_hard_mode(arg)),
        "stash" => {
            let first = args
                .iter()
                .find(|arg| !arg.starts_with('-'))
                .map(String::as_str)
                .unwrap_or("push");
            !STASH_SAFE_ACTIONS.contains(&first)
        }
        "clean" => !has_flag(args, "--dry-run", 'n', true),
        "restore" => {
            has_flag(args, "--worktree", 'W', false) || !has_flag(args, "--staged", 'S', false)
        }
        other => WORKTREE_MUTATIONS.contains(&other),
    }
}

/// Block `worktree remove|move` aimed at the running root, from any directory.
fn inspect_git_worktree(args: &[String], cwd: &Path, root: &Path) -> Option<String> {
    let action_index = consume_options(args, 0, &[]);
    let action = args
        .get(action_index)
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    let target_index = consume_options(args, action_index + 1, &[]);
    if WORKTREE_TARGET_ACTIONS.contains(&action.as_str())
        && let Some(target) = args.get(target_index)
        && resolve_str(target, cwd) == *root
    {
        return Some(format!("git worktree {action}"));
    }
    None
}

/// Read one git alias via the real binary (1 s deadline, polled).
fn read_git_alias(executable: &str, target: &Path, alias: &str) -> Option<String> {
    let mut child = std::process::Command::new(executable)
        .arg("-C")
        .arg(target)
        .arg("config")
        .arg("--get")
        .arg(format!("alias.{alias}"))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let output = child.wait_with_output().ok()?;
                if !status.success() {
                    return None;
                }
                let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
                return if text.is_empty() { None } else { Some(text) };
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(_) => return None,
        }
    }
}

fn shlex_split_words(text: &str) -> Option<Vec<String>> {
    shlex_split_posix(text).ok()
}

fn inspect_git(
    executable: &str,
    args: &[String],
    current_dir: &Path,
    env: &HashMap<String, String>,
    root: &Path,
    depth: usize,
) -> Option<String> {
    let (target, subcommand, sub_args, inline_aliases) =
        git_target_and_subcommand(args, current_dir, env);
    let subcommand = subcommand?;
    if subcommand == "worktree" {
        return inspect_git_worktree(&sub_args, &target, root);
    }
    if !is_within(&target, root) {
        return None;
    }
    if mutates_worktree(&subcommand, &sub_args) {
        return Some(format!("git {subcommand}"));
    }
    if KNOWN_GIT_BUILTINS.contains(&subcommand.as_str()) || depth >= MAX_RECURSION {
        return None;
    }
    let alias = if let Some(inline) = inline_aliases.get(&subcommand) {
        inline.clone()
    } else {
        read_git_alias(executable, &target, &subcommand)?
    };
    if alias.is_empty() {
        return None;
    }
    if let Some(script) = alias.strip_prefix('!') {
        return find_mutation(script, &target, root, depth + 1);
    }
    let mut alias_args = shlex_split_words(&alias)?;
    alias_args.extend(sub_args);
    inspect_git(executable, &alias_args, &target, &HashMap::new(), root, depth + 1)
}

fn inspect_github_cli(
    executable: &str,
    args: &[String],
    current_dir: &Path,
    root: &Path,
) -> Option<String> {
    if !is_within(current_dir, root) {
        return None;
    }
    let index = consume_options(args, 0, &["-R", "--repo", "--hostname"]);
    if args.get(index..index + 2) == Some(&["pr".to_string(), "checkout".to_string()]) {
        return Some(format!("{} pr checkout", executable_name(executable)));
    }
    None
}

fn inspect_shell(
    executable: &str,
    args: &[String],
    current_dir: &Path,
    root: &Path,
    depth: usize,
) -> Option<String> {
    let _ = executable;
    shell_script_arg(args)
        .and_then(|script| find_mutation(&script, current_dir, root, depth + 1))
}

fn inspect_command(
    executable: &str,
    args: &[String],
    current_dir: &Path,
    env: &HashMap<String, String>,
    root: &Path,
    depth: usize,
) -> Option<String> {
    let name = executable_name(executable);
    if name == "git" {
        return inspect_git(executable, args, current_dir, env, root, depth);
    }
    if name == "gh" || name == "hub" {
        return inspect_github_cli(executable, args, current_dir, root);
    }
    if SHELL_EXECUTABLES.contains(&name.as_str()) {
        return inspect_shell(executable, args, current_dir, root, depth);
    }
    None
}

/// Name of the first command that would rewrite `root`, else None.
fn find_mutation(command: &str, cwd: &Path, root: &Path, depth: usize) -> Option<String> {
    if depth > MAX_RECURSION {
        return None;
    }
    let (masked_command, heredocs) = mask_heredocs(command);
    let mut starts: Vec<usize> = iter_shell_command_starts(&masked_command);
    starts.sort_unstable();
    starts.dedup();
    let mut all_starts = starts.clone();
    for heredoc in &heredocs {
        all_starts.push(heredoc.opener);
    }
    let scopes = scope_keys(&masked_command, &all_starts);
    for heredoc in &heredocs {
        if shell_consumes_heredoc(&masked_command, &starts, &scopes, heredoc.opener)
            && let Some(operation) =
                find_mutation(&heredoc.body.join(""), cwd, root, depth + 1)
        {
            return Some(operation);
        }
    }
    let mut cwd_by_scope: HashMap<Vec<i32>, PathBuf> = HashMap::new();
    let mut pending_cd: HashMap<Vec<i32>, PathBuf> = HashMap::new();
    for start in starts {
        let scope = scopes.get(&start).cloned().unwrap_or_default();
        // Inherit the parent scope's directory the first time seen.
        if !cwd_by_scope.contains_key(&scope) {
            let mut parent = scope.clone();
            parent.pop();
            let inherited = cwd_by_scope.get(&parent).cloned().unwrap_or_else(|| cwd.to_path_buf());
            cwd_by_scope.insert(scope.clone(), inherited);
        }
        if let Some(pending) = pending_cd.remove(&scope) {
            if matches!(
                operator_before(&masked_command, start).as_deref(),
                Some("&&" | ";" | "\n")
            ) {
                cwd_by_scope.insert(scope.clone(), pending);
            }
        }
        let words = shell_words_at(&masked_command, start);
        let (env, executable, args) = command_parts(&words);
        let Some(executable) = executable else {
            continue;
        };
        let current_dir = cwd_by_scope.get(&scope).cloned().unwrap_or_else(|| cwd.to_path_buf());
        if let Some(target) = cd_target(&executable, &args, &current_dir) {
            pending_cd.insert(scope.clone(), target);
        } else if let Some(operation) = inspect_command(
            &executable,
            &args,
            &current_dir,
            &env,
            root,
            depth,
        ) {
            return Some(operation);
        }
    }
    None
}

/// Quote-aware command starts (port of `_iter_shell_command_starts`).
fn iter_shell_command_starts(command: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    scan_starts_recursive(command, 0, command.len(), &mut starts);
    // Blank-line runs share one skip; comment starts are dropped. The list
    // grows during the walk (transition words append their tail), exactly
    // like the upstream `for start in starts` over a growing list.
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut run_from = usize::MAX;
    let mut run_to = 0usize;
    let mut index = 0;
    while index < starts.len() {
        let mut start = starts[index];
        index += 1;
        if !(run_from <= start && start <= run_to) {
            run_from = start;
            run_to = skip_shell_whitespace(command, start);
        }
        start = run_to;
        if start >= command.len()
            || !seen.insert(start)
            || is_shell_comment_start(command, start)
        {
            continue;
        }
        out.push(start);
        let (_, end, word) = read_shell_word(command, start);
        if SHELL_COMMAND_TRANSITIONS.contains(&word.as_str()) {
            starts.push(end);
        }
    }
    out
}

fn scan_starts_recursive(command: &str, start: usize, end: usize, starts: &mut Vec<usize>) {
    let mut skip: Option<usize> = None;
    for event in scan_shell(command, start, end, true, true, false, true, false, true) {
        let i = event.start;
        if event.kind == ScanKind::Subst {
            let inner = if command[i..].starts_with('`') {
                i + 1
            } else {
                i + 2
            };
            starts.push(inner);
            let inner_end = match event.end {
                None => end,
                Some(j) => j.saturating_sub(1),
            };
            scan_starts_recursive(command, inner, inner_end, starts);
        } else if event.kind == ScanKind::Char
            && event.quote.is_none()
            && Some(i) != skip
        {
            let byte = command.as_bytes()[i];
            if byte == b'(' || byte == b';' || byte == b'\n' {
                starts.push(i + 1);
            } else if byte == b'{' && (i == 0
                || {
                    let prev = command.as_bytes()[i - 1];
                    prev.is_ascii_whitespace() || b"(;&|".contains(&prev)
                })
            {
                starts.push(i + 1);
            } else if byte == b'&' || byte == b'|' {
                let repeated = i + 1 < end && command.as_bytes()[i + 1] == byte;
                if repeated {
                    skip = Some(i + 1);
                }
                starts.push(i + 1 + usize::from(repeated));
            }
        }
    }
}
