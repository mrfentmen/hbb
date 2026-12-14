//! Foreground result post-processing for the terminal tool.
//!
//! PARITY: `tools/terminal_tool_result.py` @ `a6d60ed` (292 LOC).
//!
//! Ports the pure, directly testable behavior 1:1:
//! * signal-death notes (`_interpret_signal_exit`, `_SIGNAL_EXIT_NOTES`),
//! * informational exit-code semantics (`_interpret_exit_code`,
//!   `_EXIT_CODE_SEMANTICS`, pipeline/chain base-command extraction),
//! * the cwd-fallback and environment-recreated model-facing notes,
//! * the `finalize_foreground_result` result-dict assembly (key order,
//!   omission of `None` fields, `rc=130` approval fixup, `changed_cwd`
//!   gating, spill/verification field shapes).
//!
//! PORT SEAMS (deferred subsystems, fail-open like upstream `_quiet`):
//! * `_sudo_annotations` needs `tools.terminal_tool` + `terminal_backends.sudo`
//!   + `utils.env_var_enabled` — not ported yet. The assembler takes the
//!   resulting `sudo_auth_failed` / `sudo_cache_cleared` booleans as inputs.
//! * `_apply_output_transform_hook` needs `hermes_cli.lifecycle.invoke_hook` +
//!   `approval.context` — the caller applies its hook before assembling.
//! * `_truncate_head_tail` needs `tools.results` (`get_max_bytes` /
//!   `truncate_head_tail`) — the caller truncates before assembling.
//! * redaction needs `agent.redact.redact_terminal_output` (command-aware) +
//!   `utils.text.strip_ansi` — the caller passes the redacted output. The
//!   crate's `ansi_strip::strip_ansi` and `guard::redact_secrets` are generic,
//!   not command-aware, so they are not substituted here.
//! * `_redact_spill_file` needs the spill file + redactor + exclusive-write
//!   seam — the caller passes the `(path, total_chars, note)` triple via
//!   [`SpillHandle`]; [`spill_truncation_note`] builds the exact note text.
//! * `_verification_evidence` needs `agent.verification_evidence` — the caller
//!   passes the evidence value through.
//! * `record_session_cwd` (`tools.terminal_tool`) session bookkeeping is
//!   caller-owned; [`observed_cwd`] mirrors the selection rule.
//! * `failure_hint` on `rc == 0` needs
//!   `terminal_hints.annotate_masked_success` (masked-pipeline warning),
//!   which is not ported (`terminal_hints` only has `annotate_failure`).
//!   [`failure_hint`] returns `None` on `rc == 0` and documents the gap
//!   instead of inventing the warning.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};

/// Model-facing warning attached when the backend replaced its
/// container/sandbox mid-command (out-of-band removal).
///
/// PARITY: `_ENV_RECREATED_NOTE`.
pub const ENV_RECREATED_NOTE: &str = "The execution environment was recreated while running this command (the previous container/sandbox was gone). Persistent files were restored where the backend supports it, but background processes and any files outside persisted paths from earlier commands may be lost \u{2014} verify state before relying on prior work.";

/// Curated signal-death note by signum. `None` means no curated note.
///
/// PARITY: `_SIGNAL_EXIT_NOTES` (130/SIGINT deliberately absent — the
/// executor owns `rc=130` interrupt-marker handling).
fn signal_exit_note_for_signum(signum: i32) -> Option<&'static str> {
    match signum {
        3 => Some("SIGQUIT (quit from keyboard)"),
        4 => Some("SIGILL (illegal instruction \u{2014} corrupt binary or wrong architecture)"),
        6 => Some("SIGABRT (abort \u{2014} assertion failure, fatal runtime error, or glibc abort)"),
        7 => Some("SIGBUS (bus error \u{2014} misaligned or unmapped memory access)"),
        8 => Some("SIGFPE (fatal arithmetic error, e.g. integer division by zero)"),
        9 => Some(
            "SIGKILL \u{2014} often the kernel OOM killer on memory exhaustion, or an explicit kill -9",
        ),
        11 => Some("SIGSEGV (segmentation fault \u{2014} the program crashed)"),
        13 => Some("SIGPIPE (wrote to a closed pipe \u{2014} e.g. output piped to a reader that exited)"),
        15 => Some("SIGTERM (terminated \u{2014} kill/timeout or shutdown requested it to stop)"),
        24 => Some("SIGXCPU (CPU time limit exceeded)"),
        25 => Some("SIGXFSZ (file size limit exceeded)"),
        _ => None,
    }
}

/// `signal.Signals(signum).name` equivalent for the generic negative-code
/// path: standard Linux signum-to-name mapping, else `"signal {signum}"`
/// (mirrors the upstream `ValueError` fallback).
fn signal_name(signum: i32) -> String {
    match signum {
        1 => "SIGHUP".to_string(),
        2 => "SIGINT".to_string(),
        3 => "SIGQUIT".to_string(),
        4 => "SIGILL".to_string(),
        5 => "SIGTRAP".to_string(),
        6 => "SIGABRT".to_string(),
        7 => "SIGBUS".to_string(),
        8 => "SIGFPE".to_string(),
        9 => "SIGKILL".to_string(),
        10 => "SIGUSR1".to_string(),
        11 => "SIGSEGV".to_string(),
        12 => "SIGUSR2".to_string(),
        13 => "SIGPIPE".to_string(),
        14 => "SIGALRM".to_string(),
        15 => "SIGTERM".to_string(),
        16 => "SIGSTKFLT".to_string(),
        17 => "SIGCHLD".to_string(),
        18 => "SIGCONT".to_string(),
        19 => "SIGSTOP".to_string(),
        20 => "SIGTSTP".to_string(),
        21 => "SIGTTIN".to_string(),
        22 => "SIGTTOU".to_string(),
        23 => "SIGURG".to_string(),
        24 => "SIGXCPU".to_string(),
        25 => "SIGXFSZ".to_string(),
        26 => "SIGVTALRM".to_string(),
        27 => "SIGPROF".to_string(),
        28 => "SIGWINCH".to_string(),
        29 => "SIGIO".to_string(),
        30 => "SIGPWR".to_string(),
        31 => "SIGSYS".to_string(),
        _ => format!("signal {signum}"),
    }
}

/// Note for a signal-termination exit code, or `None`.
///
/// PARITY: `_interpret_signal_exit`. Negative codes are definite
/// (subprocess `-signum` semantics); `128+signum` is the shell convention
/// and hedges with "usually" since a program can `exit 139` itself.
pub fn interpret_signal_exit(exit_code: i32) -> Option<String> {
    if exit_code < 0 {
        let signum = exit_code.wrapping_neg();
        if signum == 2 {
            return None;
        }
        if let Some(note) = signal_exit_note_for_signum(signum) {
            return Some(format!("Command terminated by signal {signum}: {note}"));
        }
        let name = signal_name(signum);
        return Some(format!("Command terminated by {name} (signal {signum})"));
    }
    if exit_code > 128 {
        if let Some(note) = signal_exit_note_for_signum(exit_code - 128) {
            let signum = exit_code - 128;
            return Some(format!(
                "Exit code {exit_code} usually means the command was terminated by signal {signum}: {note}"
            ));
        }
    }
    None
}

static CHAIN_SPLIT_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\s*(?:\|\||&&|[|;])\s*").expect("terminal_tool_result chain split"));

/// First non-`VAR=val` word of the last pipeline/chain segment, basename'd.
///
/// PARITY: the base-command extraction inside `_interpret_exit_code`.
/// A word counts as an assignment (and is skipped) when it contains `=`
/// without starting with `-`.
pub fn base_command(command: &str) -> String {
    let segments: Vec<&str> = CHAIN_SPLIT_RE.split(command).collect();
    let last = segments.last().copied().unwrap_or("").trim();
    for word in last.split_whitespace() {
        if word.contains('=') && !word.starts_with('-') {
            continue;
        }
        return word.rsplit('/').next().unwrap_or(word).to_string();
    }
    String::new()
}

/// Informational meaning for a non-zero exit code of a known base command.
///
/// PARITY: `_EXIT_CODE_SEMANTICS`.
pub fn exit_code_semantics(base_cmd: &str, exit_code: i32) -> Option<&'static str> {
    match (base_cmd, exit_code) {
        ("grep" | "egrep" | "fgrep" | "rg" | "ag" | "ack", 1) => {
            Some("No matches found (not an error)")
        }
        ("diff" | "colordiff", 1) => Some("Files differ (expected, not an error)"),
        ("test" | "[", 1) => Some("Condition evaluated to false (expected, not an error)"),
        ("find", 1) => Some("Some directories were inaccessible (partial results may still be valid)"),
        ("curl", 6) => Some("Could not resolve host"),
        ("curl", 7) => Some("Failed to connect to host"),
        ("curl", 22) => Some("HTTP response code indicated error (e.g. 404, 500)"),
        ("curl", 28) => Some("Operation timed out"),
        ("git", 1) => Some("Non-zero exit (often normal \u{2014} e.g. 'git diff' returns 1 when files differ)"),
        _ => None,
    }
}

/// Note for a non-zero exit code that is informational rather than an
/// error, so the model does not burn turns investigating it.
///
/// PARITY: `_interpret_exit_code`. Signal notes win over per-command
/// semantics; `0` is always `None`.
pub fn interpret_exit_code(command: &str, exit_code: i32) -> Option<String> {
    if exit_code == 0 {
        return None;
    }
    if let Some(note) = interpret_signal_exit(exit_code) {
        return Some(note);
    }
    exit_code_semantics(&base_command(command), exit_code).map(str::to_string)
}

/// Model-facing notice that the working directory was gone and the command
/// ran elsewhere.
///
/// PARITY: `_cwd_fallback_note`. `None` unless `fallback` is an object with
/// a non-empty string `used`. A missing `requested` renders as `None`,
/// matching the upstream f-string.
pub fn cwd_fallback_note(fallback: Option<&Value>) -> Option<String> {
    let obj = fallback?.as_object()?;
    let used = obj.get("used").and_then(Value::as_str).filter(|s| !s.is_empty())?;
    let requested = match obj.get("requested") {
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
        None => "None".to_string(),
    };
    Some(format!(
        "Working directory {requested} no longer exists or is not accessible; this command ran in {used} instead, so relative paths resolved there. Check where you are before anything destructive and `cd` to the intended directory explicitly."
    ))
}

/// Select the finished command's cwd for session bookkeeping.
///
/// PARITY: the `observed_cwd` selection in `finalize_foreground_result`:
/// only when the command reported `cwd_observed`; prefer the result's own
/// `cwd`, fall back to the shared `env.cwd` compat value.
pub fn observed_cwd(
    cwd_observed: bool,
    result_cwd: Option<&str>,
    env_cwd: Option<&str>,
) -> Option<String> {
    if !cwd_observed {
        return None;
    }
    let cwd = result_cwd
        .filter(|s| !s.is_empty())
        .or_else(|| env_cwd.filter(|s| !s.is_empty()))?;
    Some(cwd.to_string())
}

/// The `cwd` echo field: the observed directory when the command changed
/// it, else `None`.
///
/// PARITY: the `changed_cwd` block in `finalize_foreground_result`
/// (`os.path.realpath` comparison, best-effort). Canonicalization failure
/// falls back to a lexical comparison and never raises.
pub fn changed_cwd(observed: Option<&str>, command_cwd: Option<&str>) -> Option<String> {
    let observed = observed.filter(|s| !s.is_empty())?;
    let command_cwd = command_cwd.filter(|s| !s.is_empty())?;
    let canonical = |p: &str| {
        std::fs::canonicalize(p)
            .map(|c| c.to_string_lossy().into_owned())
            .unwrap_or_else(|_| p.to_string())
    };
    if canonical(observed) != canonical(command_cwd) {
        Some(observed.to_string())
    } else {
        None
    }
}

/// Approval-note fixup for `rc=130`: an interrupted approved run keeps the
/// audit note but must never imply success.
///
/// PARITY: `approval_note.rstrip(".") + ", then interrupted."` when
/// `returncode == 130` and the output carries the interrupt marker.
pub fn adjust_approval_note(
    approval_note: Option<&str>,
    returncode: i32,
    output: &str,
) -> Option<String> {
    let note = approval_note.filter(|s| !s.is_empty())?;
    if returncode == 130 && output.contains("[Command interrupted]") {
        Some(format!("{}, then interrupted.", note.trim_end_matches('.')))
    } else {
        Some(note.to_string())
    }
}

/// Recovery hint for a foreground result.
///
/// PARITY: `_failure_hint`. Non-zero with no `exit_note` delegates to the
/// real `terminal_hints::annotate_failure`; a present `exit_note`
/// suppresses the pattern hint. `rc == 0` returns `None` here because the
/// masked-pipeline warning (`annotate_masked_success`) is not ported yet.
pub fn failure_hint(
    command: &str,
    returncode: i32,
    output: &str,
    exit_note: Option<&str>,
) -> Option<String> {
    if returncode == 0 || exit_note.is_some() {
        return None;
    }
    crate::terminal_hints::annotate_failure(command, returncode, output)
}

/// Exact truncation note for a spill handle.
///
/// PARITY: the `note` in `_redact_spill_file` (`{total_chars:,}` grouping).
pub fn spill_truncation_note(total_chars: usize, path: &str) -> String {
    format!(
        "Output exceeded the capture window (head+tail shown). Full output ({} chars) saved to {path} \u{2014} search it with search_files or page it with read_file instead of re-running the command.",
        group_thousands(total_chars)
    )
}

fn group_thousands(n: usize) -> String {
    let digits = n.to_string();
    let bytes = digits.as_bytes();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(*b as char);
    }
    out
}

/// Spill triple for the result dict: `(total_chars, path, note)`.
///
/// PARITY: the `[("output_total_chars", ...), ("full_output_path", ...),
/// ("truncation_note", ...)]` shape from `_redact_spill_file`. File
/// redaction itself is caller-owned (deferred redactor seam).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpillHandle {
    pub total_chars: usize,
    pub path: String,
    pub note: String,
}

impl SpillHandle {
    pub fn new(total_chars: usize, path: &str) -> Self {
        let note = spill_truncation_note(total_chars, path);
        Self {
            total_chars,
            path: path.to_string(),
            note,
        }
    }
}

/// Already-processed optional fields for the foreground result JSON, in
/// upstream order. `None` means "omit the key".
///
/// PARITY: the `optional_fields` list in `finalize_foreground_result`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ForegroundExtra {
    pub changed_cwd: Option<String>,
    pub environment_recreated: bool,
    pub cwd_fallback: Option<String>,
    pub spill: Option<SpillHandle>,
    pub verification_evidence: Option<Value>,
    pub approval_note: Option<String>,
    pub exit_note: Option<String>,
    pub hint: Option<String>,
    pub sudo_auth_failed: bool,
    pub sudo_cache_cleared: bool,
}

/// Assemble the tool-result JSON string.
///
/// PARITY: the `result_dict` + `optional_fields` tail of
/// `finalize_foreground_result` — base keys `output`/`exit_code`/`error`
/// (always `null`), then present-only optional keys in upstream order,
/// serialized with `ensure_ascii=False` semantics (serde_json preserves
/// non-ASCII by default).
pub fn build_foreground_result_json(
    output: &str,
    returncode: i32,
    extra: &ForegroundExtra,
) -> String {
    let mut map = serde_json::Map::with_capacity(16);
    map.insert("output".to_string(), json!(output));
    map.insert("exit_code".to_string(), json!(returncode));
    map.insert("error".to_string(), Value::Null);
    if let Some(cwd) = &extra.changed_cwd {
        map.insert("cwd".to_string(), json!(cwd));
    }
    if extra.environment_recreated {
        map.insert("environment_recreated".to_string(), json!(ENV_RECREATED_NOTE));
    }
    if let Some(note) = &extra.cwd_fallback {
        map.insert("cwd_fallback".to_string(), json!(note));
    }
    if let Some(spill) = &extra.spill {
        map.insert("output_total_chars".to_string(), json!(spill.total_chars));
        map.insert("full_output_path".to_string(), json!(spill.path));
        map.insert("truncation_note".to_string(), json!(spill.note));
    }
    if let Some(evidence) = &extra.verification_evidence {
        map.insert("verification_evidence".to_string(), evidence.clone());
    }
    if let Some(approval) = &extra.approval_note {
        map.insert("approval".to_string(), json!(approval));
    }
    if let Some(note) = &extra.exit_note {
        map.insert("exit_code_meaning".to_string(), json!(note));
    }
    if let Some(hint) = &extra.hint {
        map.insert("hint".to_string(), json!(hint));
    }
    if extra.sudo_auth_failed {
        map.insert("sudo_auth_failed".to_string(), json!(true));
    }
    if extra.sudo_cache_cleared {
        map.insert("sudo_cache_cleared".to_string(), json!(true));
    }
    serde_json::to_string(&Value::Object(map)).expect("foreground result json")
}
