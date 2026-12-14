//! Self-repo git mutation guard, ported from
//! `approval/detection/self_repo_guard.py` @ a6d60ed (567 LOC).
//!
//! SHIM RELATIONSHIP: `tools/self_repo_guard.py` @ a6d60ed is a 34-line
//! generated shim (`scripts/move/generate_shims.py`) that forwards to
//! `approval.detection.self_repo_guard`. The real behavior lives in the
//! latter; this module ports that target.
//!
//! Detects shell commands that would rewrite the live source checkout
//! backing this process (`git checkout/switch/rebase/merge/pull/restore/
//! clean/cherry-pick/revert/bisect`, conditional `reset/stash/clean/restore`,
//! `git worktree move/remove` aimed at the root, `gh/hub pr checkout`,
//! through `sudo/env/...` wrappers, nested `sh -c` payloads, `$(...)`/backtick
//! substitutions, `cd` tracking, and heredoc bodies piped into a bare shell).
//!
//! DOCUMENTED DIVERGENCES:
//! - `get_running_source_root` anchors at `HERMES_PROJECT_ROOT` or the
//!   compile-time workspace root and requires a `.git` entry (file or dir,
//!   so worktree checkouts count). Upstream anchors at
//!   `hermes_cli._startup_fast.project_root_str()` (runtime `__file__`).
//! - `guard_active` is compile-time `cfg!(target_os = "windows")`.
//!   Upstream reads runtime `os.name == "nt"`; cross-compiled binaries
//!   report the target, not the host.
//! - Shell lexing is a bounded quote/escape/comment scanner, not the full
//!   `patterns._scan_shell` + `parser_budget` state machine. Quoted text,
//!   `#` comments, `$(...)`/backticks, and `; && || | & ( {` separators are
//!   honored; exotic ANSI-C `$'...'` and parser-budget aborts are not.
//!   Word deobfuscation strips quotes and backslash escapes; it does not
//!   expand `$VAR`/globs (detection only needs verbs, flags, and paths).
//! - `git config --get alias.*` runs without the 1s upstream timeout (std
//!   `Command` has no timeout); a hung git fails open to `None` on error.
//! - The block message derives scratch from
//!   `<hermes home>/cache/scratch` without creating/pruning it. Upstream
//!   `get_scratch_dir()` creates (owner-only) and prunes idle entries.
//!   Use [`block_message_with_scratch`] for deterministic messages.
//! - Heredoc bodies are masked line-wise (`<<[-]` + quoted/bare delimiter,
//!   backslash-newline joins preserved by width). A body piped into a bare
//!   shell (`bash`, `sh`, `dash`, `ksh`, `zsh` with no `-c` and no script
//!   operand) is scanned as a script, matching upstream.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

const MAX_RECURSION: u32 = 4;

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
const WORKTREE_TARGET_ACTIONS: &[&str] = &["move", "remove"];
const STASH_SAFE_ACTIONS: &[&str] = &["list", "show", "create", "store", "drop", "clear"];
const RESET_WORKTREE_MODES: &[&str] = &["--hard", "--merge", "--keep"];
const KNOWN_GIT_BUILTINS: &[&str] = &[
    "add", "am", "apply", "blame", "branch", "bundle", "cat-file", "clean", "clone", "commit",
    "config", "describe", "diff", "fetch", "format-patch", "grep", "help", "init", "log",
    "ls-files", "ls-remote", "ls-tree", "maintenance", "merge-base", "mv", "notes", "push",
    "range-diff", "reflog", "remote", "repack", "replace", "reset", "restore", "rev-list",
    "rev-parse", "rm", "shortlog", "show", "show-ref", "stash", "status", "submodule", "tag",
    "worktree",
];
const SHELL_EXECUTABLES: &[&str] = &["bash", "dash", "ksh", "sh", "zsh"];

/// Windows-only guard: rewriting the live checkout can corrupt the running
/// process (locked `.py`/`.pyd`). On POSIX the guard stays off.
///
/// PARITY: `guard_active()` (`os.name == "nt"`).
pub fn guard_active() -> bool {
    cfg!(target_os = "windows")
}

/// The source checkout backing this process, if there is one.
///
/// PARITY: `get_running_source_root()`; anchor divergence documented above.
pub fn get_running_source_root() -> Option<PathBuf> {
    let root = if let Some(v) = std::env::var_os("HERMES_PROJECT_ROOT") {
        let p = PathBuf::from(v);
        if p.as_os_str().is_empty() {
            return None;
        }
        p
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    };
    if root.join(".git").exists() {
        Some(root)
    } else {
        None
    }
}

/// `(blocked, message)`: whether `command` would rewrite the live checkout.
///
/// `cwd` is the shell's working directory; `source_root` overrides
/// [`get_running_source_root`] (tests pass an explicit temp root).
/// `None` root or empty command never blocks.
///
/// PARITY: `detect_self_repo_git_mutation()`.
pub fn detect_self_repo_git_mutation(
    command: &str,
    cwd: Option<&Path>,
    source_root: Option<&Path>,
) -> (bool, Option<String>) {
    let root_opt: Option<PathBuf> = match source_root {
        Some(r) => Some(r.to_path_buf()),
        None => get_running_source_root(),
    };
    let Some(root) = root_opt else {
        return (false, None);
    };
    if command.is_empty() {
        return (false, None);
    }
    let base = Path::new("/");
    let root = resolve_path(&root.to_string_lossy(), base);
    let cwd_path = match cwd {
        Some(c) => resolve_path(&c.to_string_lossy(), base),
        None => resolve_path("/", base),
    };
    match find_mutation(command, &cwd_path, &root, 0) {
        Some(op) => (true, Some(block_message(&op, &root))),
        None => (false, None),
    }
}

/// Block message steering agents to a disk-backed scratch clone.
///
/// PARITY: `_block_message()`; scratch derivation divergence documented above.
pub fn block_message(operation: &str, root: &Path) -> String {
    let scratch = hermes_constants::home::get_hermes_home().join("cache/scratch");
    block_message_with_scratch(operation, root, &scratch)
}

/// Deterministic [`block_message`] with an explicit scratch dir (tests).
pub fn block_message_with_scratch(operation: &str, root: &Path, scratch: &Path) -> String {
    format!(
        "Blocked: `{operation}` would rewrite Hermes's live source checkout ({}) and can mix module versions in this running process. Use a separate worktree or a shared clone on real disk, e.g. `git clone --shared {} {}/<task>` \u{2014} avoid /tmp for clones that install node/python deps: /tmp is usually RAM-backed tmpfs and a few dependency installs can fill it and ENOSPC other work. Delete the clone when the branch is pushed. To change this checkout, stop Hermes, run the command externally, then restart Hermes.",
        root.display(),
        root.display(),
        scratch.display()
    )
}

// ── paths ────────────────────────────────────────────────────────────────

fn expand_tilde(s: &str) -> String {
    if s == "~" || s.starts_with("~/") || s.starts_with("~\\") {
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_default();
        if s.len() == 1 {
            return home;
        }
        return format!("{home}{}", &s[1..]);
    }
    s.to_string()
}

fn lexical_clean(p: &Path) -> PathBuf {
    let mut parts: Vec<Component<'_>> = Vec::new();
    let mut is_abs = false;
    for c in p.components() {
        match c {
            Component::Prefix(_) => parts.push(c),
            Component::RootDir => {
                is_abs = true;
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if let Some(Component::Normal(_)) = parts.last() {
                    parts.pop();
                }
            }
            Component::Normal(_) => parts.push(c),
        }
    }
    let mut out = PathBuf::new();
    if is_abs {
        out.push("/");
    }
    for part in parts {
        if let Component::Normal(s) = part {
            out.push(s);
        } else if let Component::Prefix(p) = part {
            out.push(p.as_os_str());
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

fn resolve_path(path_str: &str, base: &Path) -> PathBuf {
    let expanded = expand_tilde(path_str);
    let joined = if Path::new(&expanded).is_absolute() {
        PathBuf::from(&expanded)
    } else {
        base.join(&expanded)
    };
    let cleaned = lexical_clean(&joined);
    std::fs::canonicalize(&cleaned).unwrap_or(cleaned)
}

fn is_within(path: &Path, root: &Path) -> bool {
    path == root || path.starts_with(root)
}

fn executable_name(value: &str) -> String {
    let fwd = value.replace('\\', "/");
    let base = fwd.rsplit('/').next().unwrap_or(&fwd);
    let stripped = if base.len() > 4 && base.to_ascii_lowercase().ends_with(".exe") {
        &base[..base.len() - 4]
    } else {
        base
    };
    stripped.to_ascii_lowercase()
}

// ── shell scanning ───────────────────────────────────────────────────────

fn is_comment_start(cmd: &str, i: usize) -> bool {
    let b = cmd.as_bytes();
    if b[i] != b'#' {
        return false;
    }
    if i == 0 {
        return true;
    }
    matches!(b[i - 1], b' ' | b'\t' | b'\n' | b';' | b'&' | b'|' | b'(' | b')' | b'{' | b'}')
}

/// Byte offsets where a simple command starts (0 plus after each unquoted
/// separator, `(`, `{`, `$(`, backtick, or newline).
fn command_starts(cmd: &str) -> Vec<usize> {
    let b = cmd.as_bytes();
    let n = b.len();
    let mut starts = vec![0];
    let mut quote: Option<u8> = None;
    let mut i = 0;
    while i < n {
        let c = b[i];
        if quote == Some(b'\'') {
            if c == b'\'' {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == b'\\' {
            i += if i + 1 < n { 2 } else { 1 };
            continue;
        }
        if let Some(q) = quote {
            if c == q {
                quote = None;
                i += 1;
                continue;
            }
            if c == b'$' && i + 1 < n && b[i + 1] == b'(' {
                starts.push(i + 2);
                i += 2;
                continue;
            }
            if c == b'`' {
                starts.push(i + 1);
                i += 1;
                continue;
            }
            i += 1;
            continue;
        }
        match c {
            b'\'' | b'"' => {
                quote = Some(c);
                i += 1;
            }
            b'#' if is_comment_start(cmd, i) => {
                while i < n && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'$' if i + 1 < n && b[i + 1] == b'(' => {
                starts.push(i + 2);
                i += 2;
            }
            b'`' => {
                starts.push(i + 1);
                i += 1;
            }
            b';' | b'&' | b'|' | b'\n' | b'(' | b'{' => {
                i += 1;
                if (c == b'&' || c == b'|') && i < n && b[i] == c {
                    i += 1;
                }
                while i < n && (b[i] == b' ' || b[i] == b'\t') {
                    i += 1;
                }
                if i < n && b[i] != b'\n' {
                    starts.push(i);
                } else if i < n && b[i] == b'\n' {
                    i += 1;
                    while i < n && (b[i] == b' ' || b[i] == b'\t' || b[i] == b'\n') {
                        i += 1;
                    }
                    if i < n {
                        starts.push(i);
                    }
                }
            }
            _ => {
                i += 1;
            }
        }
    }
    starts.sort_unstable();
    starts.dedup();
    starts
}

/// Enclosing `(`/`$(`/backtick openers for one command start.
fn scope_of(cmd: &str, upto: usize) -> Vec<usize> {
    let b = cmd.as_bytes();
    let n = upto.min(b.len());
    let mut stack: Vec<usize> = Vec::new();
    let mut quote: Option<u8> = None;
    let mut backtick_open: Option<usize> = None;
    let mut i = 0;
    while i < n {
        let c = b[i];
        if quote == Some(b'\'') {
            if c == b'\'' {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == b'\\' {
            i += if i + 1 < n { 2 } else { 1 };
            continue;
        }
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else if c == b'$' && i + 1 < n && b[i + 1] == b'(' {
                stack.push(i);
                i += 2;
                continue;
            } else if c == b'`' {
                if backtick_open.is_some() {
                    backtick_open = None;
                    stack.pop();
                } else {
                    backtick_open = Some(i);
                    stack.push(i);
                }
            }
            i += 1;
            continue;
        }
        match c {
            b'\'' | b'"' => {
                quote = Some(c);
                i += 1;
            }
            b'$' if i + 1 < n && b[i + 1] == b'(' => {
                stack.push(i);
                i += 2;
            }
            b'`' => {
                if backtick_open.is_some() {
                    backtick_open = None;
                    stack.pop();
                } else {
                    backtick_open = Some(i);
                    stack.push(i);
                }
                i += 1;
            }
            b'(' => {
                stack.push(i);
                i += 1;
            }
            b')' => {
                stack.pop();
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
    stack
}

/// Operator (or newline) immediately before `start`.
fn operator_before(cmd: &str, start: usize) -> Option<String> {
    let head = cmd[..start.min(cmd.len())].trim_end();
    for tail in [head.get(head.len().saturating_sub(2)..), head.get(head.len().saturating_sub(1)..)] {
        if let Some(t) = tail {
            if matches!(t, "&&" | "||" | ";" | "|" | "&" | "(" | "{") {
                return Some(t.to_string());
            }
        }
    }
    let trimmed_len = head.len();
    if cmd[..start.min(cmd.len())].len() > trimmed_len
        && cmd[trimmed_len..start.min(cmd.len())].contains('\n')
    {
        return Some("\n".to_string());
    }
    None
}

/// Parse one shell word at `cursor`; returns (raw, end).
fn read_one_word(cmd: &str, cursor: usize) -> (String, usize) {
    let b = cmd.as_bytes();
    let n = b.len();
    let mut i = cursor;
    let mut raw = String::new();
    let mut quote: Option<u8> = None;
    let mut has = false;
    while i < n {
        let c = b[i];
        if quote == Some(b'\'') {
            raw.push(c as char);
            if c == b'\'' {
                quote = None;
            }
            i += 1;
            has = true;
            continue;
        }
        if c == b'\\' && quote != Some(b'\'') && i + 1 < n {
            raw.push('\\');
            raw.push(b[i + 1] as char);
            i += 2;
            has = true;
            continue;
        }
        if let Some(q) = quote {
            raw.push(c as char);
            if c == q {
                quote = None;
            }
            i += 1;
            has = true;
            continue;
        }
        match c {
            b'\'' | b'"' => {
                quote = Some(c);
                raw.push(c as char);
                i += 1;
                has = true;
            }
            b' ' | b'\t' | b'\n' | b';' | b'&' | b'|' | b'(' | b')' | b'{' | b'}' | b'<' | b'>' => {
                break;
            }
            b'#' if !has && is_comment_start(cmd, i) => break,
            b'$' if i + 1 < n && (b[i + 1] == b'(' || b[i + 1] == b'{') => {
                // `$(...)` / `${...}` stays one word (outer command sees it as
                // data; the inner command is visited via its own start).
                let open = b[i + 1];
                let close = if open == b'(' { b')' } else { b'}' };
                raw.push('$');
                raw.push(open as char);
                i += 2;
                has = true;
                let mut depth = 1;
                let mut q: Option<u8> = None;
                while i < n && depth > 0 {
                    let d = b[i];
                    if q == Some(b'\'') {
                        raw.push(d as char);
                        if d == b'\'' {
                            q = None;
                        }
                        i += 1;
                        continue;
                    }
                    if d == b'\\' && i + 1 < n {
                        raw.push(d as char);
                        raw.push(b[i + 1] as char);
                        i += 2;
                        continue;
                    }
                    if let Some(qq) = q {
                        raw.push(d as char);
                        if d == qq {
                            q = None;
                        }
                        i += 1;
                        continue;
                    }
                    if d == b'\'' || d == b'"' {
                        q = Some(d);
                        raw.push(d as char);
                        i += 1;
                        continue;
                    }
                    if open == b'(' && d == b'(' {
                        depth += 1;
                    }
                    if d == close {
                        depth -= 1;
                    }
                    raw.push(d as char);
                    i += 1;
                }
            }
            b'`' => {
                raw.push('`');
                i += 1;
                has = true;
                while i < n {
                    let d = b[i];
                    raw.push(d as char);
                    i += 1;
                    if d == b'\\' && i < n {
                        raw.push(b[i] as char);
                        i += 1;
                        continue;
                    }
                    if d == b'`' {
                        break;
                    }
                }
            }
            _ => {
                raw.push(c as char);
                i += 1;
                has = true;
            }
        }
    }
    (raw, i)
}

/// Strip quotes/backslash escapes for detection (`'git'` → `git`).
fn deobfuscate_word(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let b = raw.as_bytes();
    let mut i = 0;
    let mut quote: Option<u8> = None;
    while i < b.len() {
        let c = b[i];
        if quote == Some(b'\'') {
            if c == b'\'' {
                quote = None;
            } else {
                out.push(c as char);
            }
            i += 1;
            continue;
        }
        if c == b'\\' && quote != Some(b'\'') && i + 1 < b.len() {
            out.push(b[i + 1] as char);
            i += 2;
            continue;
        }
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else {
                out.push(c as char);
            }
            i += 1;
            continue;
        }
        if c == b'\'' || c == b'"' {
            quote = Some(c);
            i += 1;
            continue;
        }
        out.push(c as char);
        i += 1;
    }
    out
}

/// Words of the simple command at `start` (max 64; stops at newline,
/// redirection, or `#` comment; fd prefix `2>` is not an operand).
fn shell_words_at(cmd: &str, start: usize) -> Vec<String> {
    let mut words = Vec::new();
    let mut cursor = start;
    let n = cmd.len();
    for _ in 0..64 {
        while cursor < n && (cmd.as_bytes()[cursor] == b' ' || cmd.as_bytes()[cursor] == b'\t') {
            cursor += 1;
        }
        if cursor >= n || cmd.as_bytes()[cursor] == b'\n' {
            break;
        }
        if is_comment_start(cmd, cursor) {
            break;
        }
        let (raw, end) = read_one_word(cmd, cursor);
        if raw.is_empty() || end == cursor {
            break;
        }
        if !words.is_empty() && cmd[cursor..end.min(n)].contains('\n') {
            break;
        }
        let rest = &cmd[end..];
        if raw.chars().all(|c| c.is_ascii_digit())
            && (rest.starts_with('<') || rest.starts_with('>'))
        {
            break;
        }
        words.push(deobfuscate_word(&raw));
        cursor = end;
    }
    words
}

fn consume_options(words: &[String], start: usize, with_arg: &[&str]) -> usize {
    let mut i = start;
    while i < words.len() && words[i].starts_with('-') && words[i] != "-" {
        if words[i] == "--" {
            return i + 1;
        }
        if with_arg.contains(&words[i].as_str()) && !words[i].contains('=') {
            i += 2;
        } else {
            i += 1;
        }
    }
    i
}

fn wrapper_options(exe: &str) -> Option<&'static [&'static str]> {
    match exe {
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

/// Split leading `VAR=value` assignments and wrappers → (env, executable, args).
fn command_parts(words: &[String]) -> (HashMap<String, String>, Option<String>, Vec<String>) {
    let mut env = HashMap::new();
    let mut i = 0;
    while i < words.len() {
        if let Some(eq) = words[i].find('=') {
            let (name, _) = words[i].split_at(eq);
            if !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
                && name.chars().next().map(|c| c.is_ascii_alphabetic() || c == '_').unwrap_or(false)
            {
                env.insert(name.to_string(), words[i][eq + 1..].to_string());
                i += 1;
                continue;
            }
        }
        let exe = executable_name(&words[i]);
        let Some(opts) = wrapper_options(&exe) else {
            return (env, Some(words[i].clone()), words[i + 1..].to_vec());
        };
        if exe == "command" && words.get(i + 1).map(|s| s == "-v" || s == "-V").unwrap_or(false) {
            break; // `command -v/-V` only reports; nothing runs
        }
        i = consume_options(words, i + 1, opts);
    }
    (env, None, Vec::new())
}

fn cd_target(executable: &str, args: &[String], cwd: &Path) -> Option<PathBuf> {
    if !matches!(executable_name(executable).as_str(), "cd" | "pushd") {
        return None;
    }
    let idx = consume_options(args, 0, &[]);
    let target = args.get(idx)?;
    if target == "-" {
        return None;
    }
    let resolved = resolve_path(target, cwd);
    if resolved.is_dir() {
        Some(resolved)
    } else {
        None
    }
}

/// Script string owned by a shell's `-c`, if present.
fn shell_script_arg(args: &[String]) -> Option<String> {
    if let Some(pos) = args.iter().position(|a| a == "-c") {
        return args.get(pos + 1).cloned();
    }
    // Permissive fallback for zsh/dash/ksh letter groups (`zsh -yc`, but not
    // bare `--` and not `+O`-style plus-options).
    for (i, a) in args.iter().enumerate() {
        if a == "--" {
            return None;
        }
        if a.starts_with('+') {
            continue;
        }
        if a.starts_with('-') && !a.starts_with("--") && a[1..].contains('c') {
            return args.get(i + 1).cloned();
        }
        if !a.starts_with('-') && !a.starts_with('+') {
            return None;
        }
    }
    None
}

fn executes_heredoc_body(words: &[String]) -> bool {
    let (_, exe, args) = command_parts(words);
    let Some(e) = exe else { return false };
    if !SHELL_EXECUTABLES.contains(&executable_name(&e).as_str()) {
        return false;
    }
    if shell_script_arg(&args).is_some() {
        return false;
    }
    !args.iter().any(|a| !a.is_empty() && !a.starts_with('-'))
}

// ── heredocs ─────────────────────────────────────────────────────────────

struct Heredoc {
    delimiter: String,
    strip_tabs: bool,
    opener: usize,
    body: Vec<String>,
}

fn heredoc_specs(line: &str) -> Vec<(bool, String)> {
    let mut specs = Vec::new();
    let b = line.as_bytes();
    let mut i = 0;
    let mut quote: Option<u8> = None;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = quote {
            if c == b'\\' && q == b'"' && i + 1 < b.len() {
                i += 2;
                continue;
            }
            if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == b'\'' || c == b'"' {
            quote = Some(c);
            i += 1;
            continue;
        }
        if line[i..].starts_with("<<") && !line[i..].starts_with("<<<") {
            let mut j = i + 2;
            let mut dash = false;
            if b.get(j) == Some(&b'-') {
                dash = true;
                j += 1;
            }
            while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
                j += 1;
            }
            if j < b.len() && (b[j] == b'\'' || b[j] == b'"') {
                let q = b[j];
                let mut k = j + 1;
                while k < b.len() && b[k] != q {
                    k += 1;
                }
                if k >= b.len() {
                    break;
                }
                let delim: String = line[j + 1..k].to_string();
                if !delim.is_empty() {
                    specs.push((dash, delim));
                }
                i = k + 1;
                continue;
            } else {
                let mut k = j;
                while k < b.len() && !matches!(b[k], b' ' | b'\t' | b';' | b'&' | b'|' | b'<' | b'>' | b'\n') {
                    k += 1;
                }
                let delim = line[j..k].to_string();
                if !delim.is_empty() && delim != "<" {
                    specs.push((dash, delim));
                }
                i = k.max(i + 1);
                continue;
            }
        }
        i += 1;
    }
    specs
}

fn mask_heredocs(command: &str) -> (String, Vec<Heredoc>) {
    let mut out = String::with_capacity(command.len());
    let mut offset = 0usize;
    let mut pending: Vec<Heredoc> = Vec::new();
    let mut finished: Vec<Heredoc> = Vec::new();
    // Join backslash-newline continuations width-preserving first.
    let joined = join_continued_lines(command);
    let lines: Vec<&str> = joined.split_inclusive('\n').collect();
    let mut li = 0;
    while li < lines.len() {
        if pending.is_empty() {
            let line = lines[li];
            li += 1;
            let mut search_from = 0;
            for (dash, delim) in heredoc_specs(line) {
                let rel = line[search_from..].find("<<").map(|p| search_from + p).unwrap_or(search_from);
                search_from = rel + 2;
                pending.push(Heredoc {
                    delimiter: delim,
                    strip_tabs: dash,
                    opener: offset + rel,
                    body: Vec::new(),
                });
            }
            out.push_str(line);
            offset += line.len();
            continue;
        }
        let line = lines[li];
        li += 1;
        let current_delim = pending[0].delimiter.clone();
        let current_strip = pending[0].strip_tabs;
        let candidate = line.trim_end_matches(['\r', '\n']).to_string();
        let matches = if current_strip {
            candidate.trim_start_matches('\t') == current_delim
        } else {
            candidate == current_delim
        };
        if matches {
            let h = pending.remove(0);
            finished.push(h);
        } else {
            pending[0].body.push(line.to_string());
        }
        // Blank the body line width-preserving (offsets preserved).
        let text_len = line.trim_end_matches(['\r', '\n']).len();
        out.push_str(&" ".repeat(text_len));
        out.push_str(&line[text_len..]);
        offset += line.len();
    }
    finished.extend(pending);
    (out, finished)
}

fn join_continued_lines(command: &str) -> String {
    let mut result = String::with_capacity(command.len());
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if matches!(chars.peek(), Some('\n')) {
                chars.next();
                result.push(' ');
                result.push(' ');
                continue;
            }
            if matches!(chars.peek(), Some('\r')) {
                // Width-preserving blank of backslash-newline.
                result.push(' ');
                result.push(' ');
                chars.next();
                if matches!(chars.peek(), Some('\n')) {
                    result.push(' ');
                    chars.next();
                }
                continue;
            }
        }
        result.push(c);
    }
    result
}

fn is_group_delim(masked: &str, index: usize) -> bool {
    let b = masked.as_bytes();
    let before = if index > 0 { b[index - 1] } else { b' ' };
    let after = if index + 1 < b.len() { b[index + 1] } else { b' ' };
    let before_ok = before.is_ascii_whitespace() || matches!(before, b'(' | b';' | b'&' | b'|');
    let after_ok = after.is_ascii_whitespace() || matches!(after, b')' | b';' | b'|' | b'&');
    before_ok && after_ok
}

fn pipeline_end(masked: &str, opener: usize) -> usize {
    let b = masked.as_bytes();
    let n = b.len();
    let mut depth: i32 = 0;
    let mut level: Option<i32> = None;
    let mut after_pipe = false;
    let mut quote: Option<u8> = None;
    let mut i = 0;
    while i < n {
        let c = b[i];
        if quote == Some(b'\'') {
            if c == b'\'' {
                quote = None;
            }
            i += 1;
            after_pipe = false;
            continue;
        }
        if c == b'\\' {
            i += if i + 1 < n { 2 } else { 1 };
            after_pipe = false;
            continue;
        }
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            i += 1;
            after_pipe = false;
            continue;
        }
        if c == b'\'' || c == b'"' {
            quote = Some(c);
            i += 1;
            after_pipe = false;
            continue;
        }
        if c == b'#' && is_comment_start(masked, i) {
            while i < n && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if level.is_none() && i >= opener {
            level = Some(depth);
        }
        if c.is_ascii_whitespace() {
            if c == b'\n' && level == Some(0) && depth == 0 && !after_pipe {
                return i;
            }
            i += 1;
            continue;
        }
        if matches!(c, b';' | b'&' | b'|') {
            if c == b'&'
                && ((i > 0 && matches!(b[i - 1], b'<' | b'>')) || masked[i..].starts_with("&>"))
            {
                i += 1;
                continue;
            }
            if c == b'|' && !masked[i..].starts_with("||") {
                after_pipe = true;
                i += 1;
                continue;
            }
            if level == Some(0) && depth == 0 && i > 0 && b[i - 1] != b'|' {
                return i;
            }
            after_pipe = false;
            i += 1;
            continue;
        }
        after_pipe = false;
        if c == b'(' || (c == b'{' && is_group_delim(masked, i)) {
            depth += 1;
        } else if c == b')' || (c == b'}' && is_group_delim(masked, i)) {
            depth -= 1;
            if let Some(lv) = level {
                if depth < lv {
                    let rest = masked[i + 1..].trim_start_matches([' ', '\t']);
                    if !rest.starts_with('|') || rest.starts_with("||") {
                        return i;
                    }
                    level = Some(depth);
                }
            }
        }
        i += 1;
    }
    n
}

fn shell_consumes_heredoc(masked: &str, starts: &[usize], opener: usize) -> bool {
    let scope = scope_of(masked, opener);
    let owner = starts
        .iter()
        .filter(|s| **s <= opener && scope_of(masked, **s) == scope)
        .max()
        .copied();
    let end = pipeline_end(masked, opener);
    let mut candidates: Vec<usize> = Vec::new();
    if let Some(o) = owner {
        candidates.push(o);
    }
    for s in starts {
        if *s > opener && *s < end {
            candidates.push(*s);
        }
    }
    candidates
        .iter()
        .any(|s| executes_heredoc_body(&shell_words_at(masked, *s)))
}

// ── git inspection ───────────────────────────────────────────────────────

fn has_flag(args: &[String], long: &str, letter: char, short_only: bool) -> bool {
    args.iter().any(|a| {
        if a == long {
            return true;
        }
        if a.starts_with('-') && a.len() > 1 && a.contains(letter) {
            if short_only && a.starts_with("--") {
                return false;
            }
            return true;
        }
        false
    })
}

fn is_reset_hard_arg(arg: &str) -> bool {
    matches!(arg, "--h" | "--ha" | "--har" | "--hard")
}

fn mutates_worktree(subcommand: &str, args: &[String]) -> bool {
    match subcommand {
        "reset" => args
            .iter()
            .any(|a| RESET_WORKTREE_MODES.contains(&a.as_str()) || is_reset_hard_arg(a)),
        "stash" => {
            let first = args.iter().find(|a| !a.starts_with('-')).map(|s| s.as_str()).unwrap_or("push");
            !STASH_SAFE_ACTIONS.contains(&first)
        }
        "clean" => !has_flag(args, "--dry-run", 'n', true),
        "restore" => has_flag(args, "--worktree", 'W', false) || !has_flag(args, "--staged", 'S', false),
        other => WORKTREE_MUTATIONS.contains(&other),
    }
}

fn record_alias(config: &str, aliases: &mut HashMap<String, String>) {
    if let Some(eq) = config.find('=') {
        let (key, value) = config.split_at(eq);
        let value = &value[1..];
        if key.to_ascii_lowercase().starts_with("alias.") {
            aliases.insert(key[6..].to_ascii_lowercase(), value.to_string());
        }
    }
}

fn git_target_and_subcommand(
    args: &[String],
    current_dir: &Path,
    env: &HashMap<String, String>,
) -> (PathBuf, Option<String>, Vec<String>, HashMap<String, String>) {
    let mut target = current_dir.to_path_buf();
    let mut work_tree: Option<String> = None;
    let mut aliases: HashMap<String, String> = HashMap::new();
    let mut i = 0;
    let global_with_arg = ["-C", "-c", "--work-tree", "--git-dir", "--namespace", "--exec-path"];
    while i < args.len() {
        let arg = &args[i];
        if arg == "--" {
            i += 1;
            break;
        }
        if !arg.starts_with('-') {
            break;
        }
        let (option, value): (Option<String>, Option<String>) = if global_with_arg.contains(&arg.as_str()) {
            let v = args.get(i + 1).cloned();
            i += 2;
            (Some(arg.clone()), v)
        } else if let Some(rest) = arg.strip_prefix("-C").filter(|r| !r.is_empty()) {
            i += 1;
            (Some("-C".to_string()), Some(rest.to_string()))
        } else if let Some(rest) = arg.strip_prefix("--work-tree=").filter(|_| arg.starts_with("--work-tree=")) {
            let _ = rest;
            i += 1;
            (
                Some("--work-tree".to_string()),
                Some(arg["--work-tree=".len()..].to_string()),
            )
        } else if let Some(rest) = arg.strip_prefix("-c").filter(|r| !r.is_empty()) {
            i += 1;
            (Some("-c".to_string()), Some(rest.to_string()))
        } else {
            i += 1;
            (None, None)
        };
        match (option.as_deref(), value) {
            (Some("-C"), Some(v)) => {
                target = resolve_path(&v, &target);
            }
            (Some("--work-tree"), Some(v)) => {
                work_tree = Some(v);
            }
            (Some("-c"), Some(v)) => {
                record_alias(&v, &mut aliases);
            }
            _ => {}
        }
    }
    if let Some(wt) = work_tree.or_else(|| env.get("GIT_WORK_TREE").cloned()) {
        target = resolve_path(&wt, &target);
    }
    let sub = args.get(i).map(|s| s.to_ascii_lowercase());
    let rest = if i < args.len() { args[i + 1..].to_vec() } else { Vec::new() };
    (target, sub, rest, aliases)
}

fn inspect_git_worktree(args: &[String], cwd: &Path, root: &Path) -> Option<String> {
    let action_idx = consume_options(args, 0, &[]);
    let action = args.get(action_idx).map(|s| s.to_ascii_lowercase());
    let target_idx = consume_options(args, action_idx + 1, &[]);
    let action = action?;
    if !WORKTREE_TARGET_ACTIONS.contains(&action.as_str()) {
        return None;
    }
    let target_str = args.get(target_idx)?;
    if target_str == "--" {
        return None;
    }
    if resolve_path(target_str, cwd) == *root {
        return Some(format!("git worktree {action}"));
    }
    None
}

fn read_git_alias(executable: &str, target: &Path, alias: &str) -> Option<String> {
    let out = std::process::Command::new(executable)
        .args(["-C", &target.to_string_lossy(), "config", "--get", &format!("alias.{alias}")])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn shlex_split(s: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut chars = s.chars().peekable();
    let mut quote: Option<char> = None;
    let mut has = false;
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            has = true;
            if c == '\\' && q == '"' {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
                continue;
            }
            if c == q {
                quote = None;
                continue;
            }
            cur.push(c);
            continue;
        }
        match c {
            '\'' | '"' => {
                quote = Some(c);
                has = true;
            }
            '\\' => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                    has = true;
                } else {
                    return None;
                }
            }
            ' ' | '\t' | '\n' | '\r' => {
                if has {
                    words.push(cur.clone());
                    cur.clear();
                    has = false;
                }
            }
            _ => {
                cur.push(c);
                has = true;
            }
        }
    }
    if quote.is_some() {
        return None;
    }
    if has {
        words.push(cur);
    }
    Some(words)
}

fn inspect_git(
    executable: &str,
    args: &[String],
    current_dir: &Path,
    env: &HashMap<String, String>,
    root: &Path,
    depth: u32,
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
    let alias = if let Some(a) = inline_aliases.get(&subcommand) {
        Some(a.clone())
    } else {
        read_git_alias(executable, &target, &subcommand)
    }?;
    if alias.starts_with('!') {
        return find_mutation(&alias[1..], &target, root, depth + 1);
    }
    let alias_args = shlex_split(&alias)?;
    let mut combined = alias_args;
    combined.extend(sub_args);
    inspect_git(executable, &combined, &target, &HashMap::new(), root, depth + 1)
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
    let idx = consume_options(args, 0, &["-R", "--repo", "--hostname"]);
    if args.get(idx).map(|s| s.as_str()) == Some("pr")
        && args.get(idx + 1).map(|s| s.as_str()) == Some("checkout")
    {
        return Some(format!("{} pr checkout", executable_name(executable)));
    }
    None
}

fn inspect_shell(
    args: &[String],
    current_dir: &Path,
    root: &Path,
    depth: u32,
) -> Option<String> {
    let script = shell_script_arg(args)?;
    find_mutation(&script, current_dir, root, depth + 1)
}

fn find_mutation(command: &str, cwd: &Path, root: &Path, depth: u32) -> Option<String> {
    if depth > MAX_RECURSION {
        return None;
    }
    let (masked, heredocs) = mask_heredocs(command);
    let starts = command_starts(&masked);
    let scopes: HashMap<usize, Vec<usize>> =
        starts.iter().map(|s| (*s, scope_of(&masked, *s))).collect();
    for h in &heredocs {
        if shell_consumes_heredoc(&masked, &starts, h.opener) {
            let body = h.body.join("");
            if let Some(op) = find_mutation(&body, cwd, root, depth + 1) {
                return Some(op);
            }
        }
        let _ = scopes.get(&h.opener);
    }
    let mut cwd_by_scope: HashMap<Vec<usize>, PathBuf> = HashMap::new();
    let mut pending_cd: HashMap<Vec<usize>, PathBuf> = HashMap::new();
    for start in &starts {
        let scope = scopes.get(start).cloned().unwrap_or_default();
        // Inherit parent scope cwd.
        if !cwd_by_scope.contains_key(&scope) {
            let mut parent = scope.clone();
            let mut base = cwd.to_path_buf();
            while !parent.is_empty() {
                parent.pop();
                if let Some(p) = cwd_by_scope.get(&parent) {
                    base = p.clone();
                    break;
                }
            }
            cwd_by_scope.insert(scope.clone(), base);
        }
        if let Some(pending) = pending_cd.remove(&scope) {
            if matches!(operator_before(&masked, *start).as_deref(), Some("&&") | Some(";") | Some("\n")) {
                cwd_by_scope.insert(scope.clone(), pending);
            }
        }
        let words = shell_words_at(&masked, *start);
        let (env, executable, args) = command_parts(&words);
        let Some(executable) = executable else { continue };
        let current_dir = cwd_by_scope.get(&scope).cloned().unwrap_or_else(|| cwd.to_path_buf());
        if let Some(target) = cd_target(&executable, &args, &current_dir) {
            pending_cd.insert(scope.clone(), target);
            continue;
        }
        let exe_name = executable_name(&executable);
        let hit = if exe_name == "git" {
            inspect_git(&executable, &args, &current_dir, &env, root, depth)
        } else if exe_name == "gh" || exe_name == "hub" {
            inspect_github_cli(&executable, &args, &current_dir, root)
        } else if SHELL_EXECUTABLES.contains(&exe_name.as_str()) {
            inspect_shell(&args, &current_dir, root, depth)
        } else {
            None
        };
        if hit.is_some() {
            return hit;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_hard_abbreviations_match() {
        for a in ["--h", "--ha", "--har", "--hard"] {
            assert!(is_reset_hard_arg(a), "{a}");
        }
        assert!(!is_reset_hard_arg("--soft"));
        assert!(!is_reset_hard_arg("--mixed"));
    }
}
