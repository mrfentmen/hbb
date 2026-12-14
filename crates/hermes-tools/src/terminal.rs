//! Terminal tool: run argv directly, never through a shell.
//!
//! The model supplies argv; the first element is the binary and the rest
//! are literal arguments. No shell string is ever built, so metacharacters
//! (`;`, `$()`, backticks, …) pass through as plain argument bytes.
//!
//! Process groups: on Unix the child becomes a session leader before exec,
//! so a timeout kills the whole tree with `killpg`, not just the parent.
//!
//! ## Failure taxonomy
//!
//! Every failure is a typed [`TerminalError`]; errors never carry output
//! bytes, only the redacted command and a short reason:
//!
//! - `EmptyArgv`: nothing to run.
//! - `Cwd`: the working directory failed sandbox resolution.
//! - `BadBinary`: the binary is missing, not executable, or contains a NUL.
//! - `Spawn`: the OS refused spawn or wait (kind only, no paths).
//! - `Timeout`: the deadline passed; the whole process group got SIGTERM,
//!   then SIGKILL after a grace period, then a direct kill as a last
//!   resort. The group is reaped before the error returns, so no zombie
//!   is left behind.
//! - `Signal`: the child died from a signal before producing an exit code.
//! - `NonZero`: normal exit with a non-zero code, plus a short stderr tail.
//!
//! ## Cleanup matrix
//!
//! | Situation | Action |
//! |---|----|
//! | Normal exit | Pipes drained on threads, child reaped via `try_wait`. |
//! | Timeout | SIGTERM the group, grace, SIGKILL the group, grace, `kill`
//! | the parent, then `wait` to reap. Stdin/out/err handles joined. |
//! | Spawn/wait error | `kill_tree` runs, then the error returns. |
//! | Signal death | Pipes drained, error carries the signal number. |
//!
//! Output is capped per stream before sanitizing, so memory stays bounded
//! no matter how much the child writes. The environment block passed to
//! the child is capped separately at [`MAX_ENV_BYTES`].
//!
//! ## Concurrency limits
//!
//! There is no session multiplexing: every call spawns exactly one process
//! group and reaps it before returning. Concurrent calls are independent
//! OS processes with no shared state, no session ids, and no redraw or
//! resize protocol — a caller that needs ordering runs the calls in order.
//! Two calls writing one file race like any two processes; use
//! [`crate::write::write_expected`] when the second write must be stale-checked.
//!
//! The multiplex-edge parity tests pin this contract: concurrent calls stay
//! isolated, no resize or redraw exists to observe, and a rapid output burst
//! is drained under a bounded cap (endless bursts end in a typed timeout).

use std::fmt;
use std::io::Read;

/// Background-process registry port (`terminal_backends.process_registry`).
pub mod process_registry;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::guard::{display_path, ApprovalMeta, GuardError, Risk, Sandbox};

/// Binaries whose normal purpose is network I/O. Invoking one classifies
/// the call as [`Risk::Network`]; anything else a terminal can run is
/// [`Risk::Destructive`], fail-closed.
const NETWORK_BINARIES: [&str; 8] = ["ssh", "scp", "sftp", "curl", "wget", "nc", "telnet", "ftp"];

/// Classify argv[0] by binary basename.
pub fn classify(argv0: &str) -> Risk {
    let base = argv0.rsplit('/').next().unwrap_or(argv0);
    if NETWORK_BINARIES.contains(&base) {
        Risk::Network
    } else {
        Risk::Destructive
    }
}

/// Default per-stream output cap (256 KiB). Reports truncation past it.
pub const DEFAULT_MAX_BYTES: u64 = 256 * 1024;

/// Cap on the total environment block (`KEY=value` bytes) passed to the
/// child, independent of the output cap. Fail-closed before spawn.
pub const MAX_ENV_BYTES: u64 = 64 * 1024;

/// Grace period after `killpg` before falling back to killing the parent.
const KILL_GRACE: Duration = Duration::from_secs(1);
/// Poll interval while waiting for exit.
const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Inputs for one terminal invocation.
#[derive(Debug, Clone)]
pub struct TerminalConfig {
    /// Sandbox the working directory must live in.
    pub sandbox: Sandbox,
    /// Working directory (absolute or sandbox-relative), resolved via the sandbox.
    pub cwd: PathBuf,
    /// Explicit `KEY=value` pairs set after clearing the environment.
    pub env: Vec<(String, String)>,
    /// Parent variables copied through the cleared environment (e.g. `PATH`).
    /// Anything not listed is dropped; secrets are never inherited by default.
    pub inherit_env: Vec<String>,
    /// Standard input for the child. `None` (default) leaves stdin null;
    /// `Some` pipes exactly these bytes, then closes the pipe.
    pub stdin: Option<Vec<u8>>,
    /// Wall-clock limit for the whole invocation, including output drain.
    pub timeout: Duration,
    /// Per-stream (stdout/stderr) byte cap.
    pub max_bytes: u64,
}

impl TerminalConfig {
    /// Minimal config: sandboxed cwd, empty environment, 30 s timeout.
    pub fn new(sandbox: Sandbox, cwd: PathBuf) -> Self {
        TerminalConfig {
            sandbox,
            cwd,
            env: Vec::new(),
            inherit_env: Vec::new(),
            stdin: None,
            timeout: Duration::from_secs(30),
            max_bytes: DEFAULT_MAX_BYTES,
        }
    }
}

/// Completed process output.
#[derive(Debug)]
pub struct TerminalOutput {
    /// Exit code when the process exited normally.
    pub code: Option<i32>,
    /// Capped stdout bytes.
    pub stdout: Vec<u8>,
    /// Capped stderr bytes.
    pub stderr: Vec<u8>,
    /// True when either stream exceeded the cap.
    pub truncated: bool,
}

/// Typed terminal failures. Display carries the redacted command and a short
/// reason only, never output bytes, so errors are safe for logs.
#[derive(Debug)]
pub enum TerminalError {
    /// No argv supplied.
    EmptyArgv,
    /// Cwd failed sandbox resolution.
    Cwd(GuardError),
    /// Binary missing or not executable.
    BadBinary(PathBuf),
    /// Spawn or wait failed (kind only; paths stay out of logs).
    Spawn(String),
    /// Wall-clock timeout; the process group was killed.
    Timeout { argv0: String, elapsed: Duration },
    /// Killed by a signal (Unix).
    Signal { argv0: String, signal: i32 },
    /// Non-zero exit; carries a short stderr tail for diagnosis.
    NonZero {
        argv0: String,
        code: i32,
        stderr_tail: String,
    },
}

impl fmt::Display for TerminalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TerminalError::EmptyArgv => write!(f, "terminal: empty argv"),
            TerminalError::Cwd(e) => write!(f, "terminal: bad cwd: {e}"),
            TerminalError::BadBinary(p) => {
                write!(f, "terminal: binary not found: {}", display_path(p))
            }
            TerminalError::Spawn(e) => write!(f, "terminal: spawn failed: {e}"),
            TerminalError::Timeout { argv0, elapsed } => write!(
                f,
                "terminal: timeout after {}ms, killed process group: {argv0}",
                elapsed.as_millis()
            ),
            TerminalError::Signal { argv0, signal } => {
                write!(f, "terminal: killed by signal {signal}: {argv0}")
            }
            TerminalError::NonZero {
                argv0,
                code,
                stderr_tail,
            } => write!(f, "terminal: exit {code}: {argv0}: {stderr_tail}"),
        }
    }
}

impl std::error::Error for TerminalError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            TerminalError::Cwd(e) => Some(e),
            _ => None,
        }
    }
}

/// Redacted one-line command for logs and approval prompts: argv[0] plus
/// argument count. Argument bytes are never rendered (they may hold secrets).
fn redacted_cmd(argv: &[String]) -> String {
    match argv.first() {
        Some(first) => format!("{first} ({} args)", argv.len() - 1),
        None => String::from("<empty>"),
    }
}

/// Approval metadata: redacted command, Network or Destructive risk,
/// deny default. Network binaries (ssh, curl, …) classify as Network;
/// every other subprocess is Destructive, fail-closed.
pub fn approval(argv: &[String]) -> ApprovalMeta {
    let risk = argv
        .first()
        .map(|a| classify(a))
        .unwrap_or(Risk::Destructive);
    ApprovalMeta {
        summary: format!("run {}", redacted_cmd(argv)),
        risk,
    }
}

/// A terminal invocation bound to a sandbox, working directory, and
/// timeout. Implements [`crate::registry::ToolHandler`] so the registry
/// can dispatch the `terminal` tool without touching process setup.
pub struct TerminalTool {
    /// Sandbox every path resolves against.
    pub sandbox: Sandbox,
    /// Default working directory; overridden per call by `cwd`.
    pub cwd: PathBuf,
    /// Default wall-clock timeout; overridden per call by `timeout_ms`.
    pub timeout: Duration,
}

impl TerminalTool {
    /// JSON schema for the `terminal` tool arguments.
    pub fn arg_schema() -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["argv"],
            "properties": {
                "argv": {"type": "array", "items": {"type": "string"}},
                "cwd": {"type": "string"},
                "timeout_ms": {"type": "integer", "minimum": 0},
                "stdin": {"type": "string"}
            }
        })
    }
}

impl crate::registry::ToolHandler for TerminalTool {
    fn call(
        &self,
        args: serde_json::Value,
        _task_id: Option<&str>,
        _user_task: Option<&str>,
    ) -> crate::registry::ToolResult {
        let argv = match crate::guard::arg_str_list(&args, "argv") {
            Ok(a) if !a.is_empty() => a,
            _ => return crate::registry::ToolResult::Text("error: missing argv".to_owned()),
        };
        let cwd = match crate::guard::arg_opt_str(&args, "cwd") {
            Ok(Some(c)) => PathBuf::from(c),
            Ok(None) => self.cwd.clone(),
            Err(e) => return crate::registry::ToolResult::Text(format!("error: {e}")),
        };
        let timeout = match crate::guard::arg_opt_u64(&args, "timeout_ms") {
            Ok(Some(ms)) => Duration::from_millis(ms),
            Ok(None) => self.timeout,
            Err(e) => return crate::registry::ToolResult::Text(format!("error: {e}")),
        };
        let stdin = match crate::guard::arg_opt_str(&args, "stdin") {
            Ok(s) => s.map(String::into_bytes),
            Err(e) => return crate::registry::ToolResult::Text(format!("error: {e}")),
        };
        let mut config = TerminalConfig::new(self.sandbox.clone(), cwd);
        config.timeout = timeout;
        config.stdin = stdin;
        match run(&argv, &config) {
            Ok(out) => {
                crate::registry::ToolResult::Text(String::from_utf8_lossy(&out.stdout).into_owned())
            }
            Err(e) => crate::registry::ToolResult::Text(format!("error: {e}")),
        }
    }
}

/// Maximum transcript entries kept; older calls are evicted first and
/// counted in [`Transcript::evicted`].
pub const MAX_TRANSCRIPT_ENTRIES: usize = 100;

/// One recorded terminal call. The command line is redacted at capture
/// (`argv0 (N args)` — argument bytes are never stored) and output is
/// the sanitized capped bytes [`run`] returns, so secret-bearing values
/// never reach the transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptEntry {
    /// Redacted command line.
    pub command: String,
    /// Exit code when the child exited normally.
    pub code: Option<i32>,
    /// Typed-error kind when the call failed (`timeout`, `spawn`, …).
    pub error: Option<String>,
    /// Sanitized stdout, capped at the call's `max_bytes`.
    pub stdout: Vec<u8>,
    /// Sanitized stderr, capped at the call's `max_bytes`.
    pub stderr: Vec<u8>,
    /// True when either stream exceeded the cap.
    pub truncated: bool,
}

/// Bounded in-memory transcript of terminal calls. Entries replay in
/// order; this is not a shell history — every call ran standalone with
/// no shared state, and the transcript only observes.
#[derive(Debug, Default)]
pub struct Transcript {
    entries: Vec<TranscriptEntry>,
    evicted: u64,
}

impl Transcript {
    /// Empty transcript.
    pub fn new() -> Self {
        Self::default()
    }

    /// Recorded entries, oldest first.
    pub fn entries(&self) -> &[TranscriptEntry] {
        &self.entries
    }

    /// Calls dropped past [`MAX_TRANSCRIPT_ENTRIES`].
    pub fn evicted(&self) -> u64 {
        self.evicted
    }

    /// Append one entry, evicting the oldest past the cap.
    fn push(&mut self, entry: TranscriptEntry) {
        if self.entries.len() >= MAX_TRANSCRIPT_ENTRIES {
            self.entries.remove(0);
            self.evicted += 1;
        }
        self.entries.push(entry);
    }

    /// Deterministic text rendering, one block per entry, for snapshots:
    /// `$ <command>`, then `exit <code>` or `error <kind>`, then the
    /// stdout text, a `[truncated]` marker when capped, then stderr.
    pub fn render(&self) -> String {
        let mut out = String::new();
        for e in &self.entries {
            out.push_str("$ ");
            out.push_str(&e.command);
            out.push('\n');
            match (e.code, &e.error) {
                (Some(code), _) => {
                    out.push_str(&format!("exit {code}\n"));
                }
                (None, Some(kind)) => {
                    out.push_str(&format!("error {kind}\n"));
                }
                (None, None) => out.push_str("exit unknown\n"),
            }
            out.push_str("out: ");
            out.push_str(&String::from_utf8_lossy(&e.stdout));
            if !e.stdout.ends_with(b"\n") {
                out.push('\n');
            }
            if e.truncated {
                out.push_str("[truncated]\n");
            }
            out.push_str("err: ");
            out.push_str(&String::from_utf8_lossy(&e.stderr));
            if !e.stderr.ends_with(b"\n") {
                out.push('\n');
            }
        }
        out
    }
}

/// Run `argv` and append a redacted entry to `transcript`. Identical to
/// [`run`] otherwise: the transcript observes, never alters, the call.
pub fn run_recorded(
    argv: &[String],
    config: &TerminalConfig,
    transcript: &mut Transcript,
) -> Result<TerminalOutput, TerminalError> {
    let command = redacted_cmd(argv);
    let result = run(argv, config);
    let entry = match &result {
        Ok(out) => TranscriptEntry {
            command,
            code: out.code,
            error: None,
            stdout: out.stdout.clone(),
            stderr: out.stderr.clone(),
            truncated: out.truncated,
        },
        Err(e) => TranscriptEntry {
            command,
            code: None,
            error: Some(error_kind(e).to_owned()),
            stdout: Vec::new(),
            stderr: Vec::new(),
            truncated: false,
        },
    };
    transcript.push(entry);
    result
}

/// Stable kind label for a terminal failure (transcript + logs).
fn error_kind(e: &TerminalError) -> &'static str {
    match e {
        TerminalError::EmptyArgv => "empty-argv",
        TerminalError::Cwd(_) => "cwd",
        TerminalError::BadBinary(_) => "bad-binary",
        TerminalError::Spawn(_) => "spawn",
        TerminalError::Timeout { .. } => "timeout",
        TerminalError::Signal { .. } => "signal",
        TerminalError::NonZero { .. } => "non-zero",
    }
}

/// Run `argv` directly (no shell) under `config`. Returns capped output on
/// success; non-zero exit, timeout, and signal are typed errors.
pub fn run(argv: &[String], config: &TerminalConfig) -> Result<TerminalOutput, TerminalError> {
    if argv.is_empty() {
        return Err(TerminalError::EmptyArgv);
    }
    // NUL bytes would panic the spawn call; reject them as a typed error.
    if argv.iter().any(|a| a.as_bytes().contains(&0)) {
        return Err(TerminalError::Spawn("nul byte in argv".to_owned()));
    }
    let start = Instant::now();
    let redacted = redacted_cmd(argv);
    let cwd = config
        .sandbox
        .resolve(&config.cwd)
        .map_err(TerminalError::Cwd)?;
    let bin = resolve_binary(&config.sandbox, &cwd, &argv[0])?;

    let mut cmd = Command::new(&bin);
    cmd.args(&argv[1..]);
    cmd.current_dir(&cwd);
    if config.stdin.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());
    // Drop the whole parent environment; copy back only allowlisted names.
    // The total block size is capped independently of output.
    let mut env_bytes: u64 = 0;
    let mut inherited: Vec<(String, std::ffi::OsString)> = Vec::new();
    for name in &config.inherit_env {
        if let Some(value) = std::env::var_os(name) {
            env_bytes += (name.len() + value.len() + 1) as u64;
            inherited.push((name.clone(), value));
        }
    }
    for (key, value) in &config.env {
        env_bytes += (key.len() + value.len() + 1) as u64;
    }
    if env_bytes > MAX_ENV_BYTES {
        return Err(TerminalError::Spawn("env block too large".to_owned()));
    }
    cmd.env_clear();
    for (name, value) in &inherited {
        cmd.env(name, value);
    }
    for (key, value) in &config.env {
        cmd.env(key, value);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // New session so killpg reaches every descendant.
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| TerminalError::Spawn(format!("{:?}", e.kind())))?;
    let pid = child.id();
    let deadline = start + config.timeout;

    // Drain both pipes on threads so a full pipe never deadlocks the child.
    // Stdin, when provided, is written then closed from its own thread.
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdin_pipe = child.stdin.take();
    let cap = config.max_bytes;
    let out_handle = std::thread::spawn(move || read_capped(stdout_pipe, cap));
    let err_handle = std::thread::spawn(move || read_capped(stderr_pipe, cap));
    let stdin_data = config.stdin.clone();
    let in_handle = std::thread::spawn(move || {
        if let (Some(mut pipe), Some(data)) = (stdin_pipe, stdin_data) {
            use std::io::Write;
            let _ = pipe.write_all(&data);
        }
        // Dropping the pipe closes stdin for the child.
    });

    // Poll for exit; kill the whole group past the deadline.
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    kill_tree(&mut child, pid);
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    let _ = in_handle.join();
                    return Err(TerminalError::Timeout {
                        argv0: redacted,
                        elapsed: start.elapsed(),
                    });
                }
                std::thread::sleep(POLL_INTERVAL);
            }
            Err(e) => {
                kill_tree(&mut child, pid);
                return Err(TerminalError::Spawn(format!("{:?}", e.kind())));
            }
        }
    };

    let (stdout, out_cut) = out_handle.join().unwrap_or_default();
    let (stderr, err_cut) = err_handle.join().unwrap_or_default();
    let _ = in_handle.join();

    // Model-facing output is sanitized: no ANSI escapes, no raw control
    // characters, no secret-looking values. Flags were measured pre-sanitize.
    let stdout = model_bytes(&stdout);
    let stderr = model_bytes(&stderr);

    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return Err(TerminalError::Signal {
                argv0: redacted,
                signal: sig,
            });
        }
    }
    match status.code() {
        Some(0) => Ok(TerminalOutput {
            code: Some(0),
            stdout,
            stderr,
            truncated: out_cut || err_cut,
        }),
        Some(code) => Err(TerminalError::NonZero {
            argv0: redacted,
            code,
            stderr_tail: tail_text(&stderr),
        }),
        None => Err(TerminalError::Signal {
            argv0: redacted,
            signal: -1,
        }),
    }
}

/// Kill the child's process group (Unix) or the child itself elsewhere.
/// Escalates: SIGTERM first so handlers flush, SIGKILL after a grace
/// period, then a direct kill on the parent as a last resort.
fn kill_tree(child: &mut std::process::Child, pid: u32) {
    #[cfg(unix)]
    unsafe {
        libc::killpg(pid as i32, libc::SIGTERM);
    }
    if wait_exit(child) {
        return;
    }
    #[cfg(unix)]
    unsafe {
        libc::killpg(pid as i32, libc::SIGKILL);
    }
    if wait_exit(child) {
        return;
    }
    let _ = child.kill();
}

/// Wait up to one grace period for the child to exit.
fn wait_exit(child: &mut std::process::Child) -> bool {
    let grace_end = Instant::now() + KILL_GRACE;
    while Instant::now() < grace_end {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            _ => std::thread::sleep(POLL_INTERVAL),
        }
    }
    false
}

/// Read a pipe to the cap plus one byte to detect truncation, then keep
/// draining into the void. The drain keeps the child from blocking or
/// dying of SIGPIPE on a full pipe; discarded bytes never accumulate, so
/// memory stays bounded by the cap no matter how much is written.
fn read_capped<R: Read>(pipe: Option<R>, cap: u64) -> (Vec<u8>, bool) {
    let mut buf = Vec::new();
    if let Some(mut p) = pipe {
        let mut limited = p.by_ref().take(cap.saturating_add(1));
        let _ = limited.read_to_end(&mut buf);
        let _ = std::io::copy(&mut p, &mut std::io::sink());
    }
    let truncated = buf.len() as u64 > cap;
    buf.truncate(cap as usize);
    (buf, truncated)
}

/// Prepare raw child output for the model: strip ANSI escapes, sanitize
/// control characters, and redact secret-looking values.
fn model_bytes(bytes: &[u8]) -> Vec<u8> {
    let stripped = strip_ansi(bytes);
    let clean = sanitize_controls(&stripped);
    crate::guard::redact_secrets(&String::from_utf8_lossy(&clean)).into_bytes()
}

/// Strip ANSI escape sequences (CSI `ESC [ … final`, OSC `ESC ] … BEL`,
/// and other two-byte `ESC` sequences). Unknown bytes pass through.
fn strip_ansi(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != 0x1B {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        // ESC: decide by the next byte.
        if i + 1 >= bytes.len() {
            break; // Trailing ESC is dropped.
        }
        match bytes[i + 1] {
            b'[' => {
                // CSI: parameters and intermediates, then a final byte.
                i += 2;
                while i < bytes.len() && !(0x40..=0x7E).contains(&bytes[i]) {
                    i += 1;
                }
                i += 1; // Skip the final byte (or run past the end).
            }
            b']' => {
                // OSC: terminated by BEL or ESC backslash.
                i += 2;
                while i < bytes.len() {
                    if bytes[i] == 0x07 {
                        i += 1;
                        break;
                    }
                    if bytes[i] == 0x1B && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                        i += 2;
                        break;
                    }
                    i += 1;
                }
            }
            _ => {
                // Other escape sequences consume one following byte.
                i += 2;
            }
        }
    }
    out
}

/// Replace raw C0 control characters (except tab and newline) and DEL
/// with the UTF-8 replacement character. Bytes above DEL pass through
/// untouched, so multi-byte UTF-8 survives.
fn sanitize_controls(bytes: &[u8]) -> Vec<u8> {
    const REPLACEMENT: &[u8] = &[0xEF, 0xBF, 0xBD];
    let mut out = Vec::with_capacity(bytes.len());
    for &b in bytes {
        if b == b'\t' || b == b'\n' || b >= 0x20 && b != 0x7F {
            out.push(b);
        } else {
            out.extend_from_slice(REPLACEMENT);
        }
    }
    out
}

/// Resolve argv[0]. Absolute paths are used as-is (canonicalized, must be
/// an executable file); relative names resolve against the sandboxed cwd
/// and must stay inside the root. Never a shell lookup of an
/// attacker-controlled `PATH`.
fn resolve_binary(sandbox: &Sandbox, cwd: &Path, argv0: &str) -> Result<PathBuf, TerminalError> {
    let candidate = Path::new(argv0);
    if candidate.is_absolute() {
        let canon = candidate
            .canonicalize()
            .map_err(|_| TerminalError::BadBinary(candidate.to_path_buf()))?;
        return check_executable(&canon);
    }
    let joined = cwd.join(candidate);
    let resolved = sandbox
        .resolve(&joined)
        .map_err(|_| TerminalError::BadBinary(joined.clone()))?;
    check_executable(&resolved)
}

/// The resolved binary must be a regular executable file.
fn check_executable(path: &Path) -> Result<PathBuf, TerminalError> {
    if !path.is_file() {
        return Err(TerminalError::BadBinary(path.to_path_buf()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = path.metadata().map(|m| m.permissions().mode()).unwrap_or(0);
        if mode & 0o111 == 0 {
            return Err(TerminalError::BadBinary(path.to_path_buf()));
        }
    }
    Ok(path.to_path_buf())
}

/// Short single-line stderr tail for error messages (last line, 200 chars,
/// control characters stripped).
fn tail_text(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let last = text.lines().last().unwrap_or("");
    last.chars()
        .map(|c| if c.is_control() { '�' } else { c })
        .take(200)
        .collect()
}

/// Answer blocking terminal queries emitted by programs inside a PTY.
///
/// A background POSIX PTY has no terminal emulator on the master side, so
/// queries such as `ESC[5n` would otherwise block the child forever. This
/// scanner strips handled queries from the output stream and returns the
/// bytes to write back; all other bytes pass through untouched.
///
/// Port of `terminal_backends.pty_query_responder` @ a6d60ed
/// (openai/codex#41436). Divergence: only the byte scanner is ported here;
/// the upstream live PTY subprocess test belongs to the PTY host, not the
/// scanner.
pub struct PtyQueryResponder {
    // Window size reports spawn dimensions; cursor reports home (1;1)
    // because no screen is emulated — a bounded answer just unblocks.
    query_responses: [(&'static [u8], Vec<u8>); 3],
    pending: Vec<u8>,
}

impl PtyQueryResponder {
    const ESC: u8 = 0x1b;
    const MAX_MODE_DIGITS: usize = 10;
    // Longest handled sequence: ESC [ ? <digits> $ p
    const MAX_QUERY_BYTES: usize = Self::MAX_MODE_DIGITS + 5;

    pub fn new(rows: u32, cols: u32) -> Self {
        Self {
            query_responses: [
                (b"\x1b[5n", b"\x1b[0n".to_vec()),
                (b"\x1b[18t", format!("\x1b[8;{rows};{cols}t").into_bytes()),
                (b"\x1b[6n", b"\x1b[1;1R".to_vec()),
            ],
            pending: Vec::new(),
        }
    }

    /// Scan one output chunk: return the chunk with handled queries removed
    /// and the replies to write to the child's stdin.
    pub fn process(&mut self, data: &[u8]) -> (Vec<u8>, Vec<u8>) {
        if self.pending.is_empty() && !data.contains(&Self::ESC) {
            return (data.to_vec(), Vec::new());
        }

        let mut output = Vec::with_capacity(data.len());
        let mut responses = Vec::new();

        for &byte in data {
            if self.pending.is_empty() && byte != Self::ESC {
                output.push(byte);
                continue;
            }

            if byte == Self::ESC {
                // A fresh ESC aborts any partial sequence; flush it through.
                output.extend_from_slice(&self.pending);
                self.pending.clear();
            }
            self.pending.push(byte);

            if self.pending.len() == 1
                || (self.pending.len() == 2 && self.pending[1] == b'[')
                || (self.pending[1] == b'['
                    && !(0x40..=0x7e).contains(&byte)
                    && self.pending.len() < Self::MAX_QUERY_BYTES)
            {
                continue;
            }

            let seq = &self.pending;
            let mut reply: Option<&[u8]> = None;
            for (query, response) in &self.query_responses {
                if seq.as_slice() == *query {
                    reply = Some(response.as_slice());
                    break;
                }
            }

            if let Some(response) = reply {
                responses.extend_from_slice(response);
            } else if seq.starts_with(b"\x1b[?") && seq.ends_with(b"$p") {
                let mode = &seq[3..seq.len() - 2];
                if !mode.is_empty()
                    && mode.len() <= Self::MAX_MODE_DIGITS
                    && mode.iter().all(u8::is_ascii_digit)
                {
                    // DEC private-mode query: report mode as unrecognized.
                    responses.extend_from_slice(b"\x1b[?");
                    responses.extend_from_slice(mode);
                    responses.extend_from_slice(b";0$y");
                } else {
                    output.extend_from_slice(seq);
                }
            } else {
                output.extend_from_slice(seq);
            }
            self.pending.clear();
        }

        (output, responses)
    }

    /// Return an incomplete trailing sequence; clears it (destructive).
    pub fn flush(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.pending)
    }
}

impl Default for PtyQueryResponder {
    fn default() -> Self {
        Self::new(24, 80)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn test_sandbox() -> (PathBuf, Sandbox) {
        let id = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("hermes-term-test-{}-{id}", std::process::id()));
        fs::create_dir_all(&dir).expect("tempdir");
        let sb = Sandbox::new(&dir).expect("sandbox");
        (dir, sb)
    }

    fn sh_config(sandbox: Sandbox, cwd: PathBuf) -> TerminalConfig {
        TerminalConfig {
            sandbox,
            cwd,
            env: Vec::new(),
            inherit_env: Vec::new(),
            stdin: None,
            timeout: Duration::from_secs(10),
            max_bytes: DEFAULT_MAX_BYTES,
        }
    }

    #[test]
    fn empty_argv_rejected() {
        let (_dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let cfg = TerminalConfig::new(sb, root);
        assert!(matches!(run(&[], &cfg), Err(TerminalError::EmptyArgv)));
        fs::remove_dir_all(&_dir).ok();
    }

    #[test]
    fn no_shell_metachars_executed() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        // If a shell interpreted this, the file would be created. It must not be.
        let marker = root.join("pwned");
        let argv = vec![
            String::from("/bin/echo"),
            String::from("x; touch"),
            marker.to_string_lossy().into_owned(),
        ];
        let cfg = sh_config(sb, root.clone());
        let out = run(&argv, &cfg).expect("echo runs");
        assert_eq!(out.code, Some(0));
        assert!(!marker.exists(), "shell metacharacters must stay literal");
        assert!(String::from_utf8_lossy(&out.stdout).contains("x; touch"));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn cwd_escape_denied() {
        let (dir, sb) = test_sandbox();
        let mut cfg = sh_config(sb, PathBuf::from("/etc"));
        cfg.timeout = Duration::from_secs(5);
        let argv = vec![String::from("/bin/echo"), String::from("hi")];
        assert!(matches!(run(&argv, &cfg), Err(TerminalError::Cwd(_))));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn child_cwd_set_without_touching_process_cwd() {
        // Task 354: the child runs in the configured directory, and the
        // agent process never chdirs — there is nothing to restore.
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let sub = root.join("work");
        fs::create_dir_all(&sub).unwrap();
        let before = std::env::current_dir().expect("process has a working directory");
        let cfg = sh_config(sb, sub.clone());
        let argv = vec![String::from("/bin/pwd")];
        let out = run(&argv, &cfg).expect("pwd runs");
        assert_eq!(out.code, Some(0));
        let seen = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            PathBuf::from(seen.trim())
                .canonicalize()
                .expect("child printed a path"),
            sub.canonicalize().expect("sandbox dir exists"),
        );
        assert_eq!(
            std::env::current_dir().expect("process still has a cwd"),
            before,
            "run must not chdir the agent process"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn capability_matrix() {
        // Task 355: the argv-only capability set, pinned. Network binaries
        // classify by basename (path prefixes do not hide them); everything
        // else is fail-closed Destructive. There is no shell to detect or
        // fall back from (tasks 351-352 are vacuous by construction).
        let rows: Vec<(&str, Risk)> = vec![
            ("ssh", Risk::Network),
            ("scp", Risk::Network),
            ("sftp", Risk::Network),
            ("curl", Risk::Network),
            ("wget", Risk::Network),
            ("nc", Risk::Network),
            ("telnet", Risk::Network),
            ("ftp", Risk::Network),
            ("/usr/bin/ssh", Risk::Network),
            ("ls", Risk::Destructive),
            ("/bin/echo", Risk::Destructive),
            ("git", Risk::Destructive),
            ("python3", Risk::Destructive),
            ("sshd", Risk::Destructive),
        ];
        for (argv0, want) in rows {
            assert_eq!(classify(argv0), want, "argv0 {argv0}");
        }
    }

    #[test]
    fn timeout_kills_sleeping_tree() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut cfg = sh_config(sb, root);
        cfg.timeout = Duration::from_millis(300);
        let argv = vec![String::from("/bin/sleep"), String::from("30")];
        let start = Instant::now();
        let err = run(&argv, &cfg).expect_err("sleep must time out");
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "kill must be prompt"
        );
        assert!(
            matches!(err, TerminalError::Timeout { .. }),
            "want Timeout, got {err}"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn output_cap_truncates() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut cfg = sh_config(sb, root);
        cfg.max_bytes = 64;
        // /bin/echo with a long argument stays fully under test control.
        let long = "y".repeat(500);
        let argv = vec![String::from("/bin/echo"), long];
        let out = run(&argv, &cfg).expect("echo runs");
        assert!(out.truncated, "500 bytes past a 64-byte cap must truncate");
        assert!(out.stdout.len() <= 64);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn nonzero_carries_tail() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let cfg = sh_config(sb, root);
        let argv = vec![
            String::from("/bin/ls"),
            String::from("/nonexistent-hermes-dir"),
        ];
        // ls resolves inside the sandbox? /nonexistent is outside: binary ok,
        // arg is data. ls exits non-zero with a stderr tail.
        let err = run(&argv, &cfg).expect_err("ls must fail");
        assert!(matches!(err, TerminalError::NonZero { .. }), "got {err}");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn secrets_not_inherited() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        std::env::set_var("HERMES_TEST_SECRET_MARKER", "s3cret-value");
        let cfg = sh_config(sb, root);
        let argv = vec![String::from("/usr/bin/env")];
        let out = run(&argv, &cfg).expect("env runs");
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            !text.contains("s3cret-value"),
            "parent secrets must not leak"
        );
        std::env::remove_var("HERMES_TEST_SECRET_MARKER");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn argv_fuzz_never_panics() {
        // Deterministic LCG over hostile argv pieces. Every case must end
        // in Ok or a typed Err; a panic fails the run.
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut state: u64 = 0x1234_5678_9abc_def0;
        let mut next = || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize
        };
        let pieces = [
            "/bin/echo",
            "-n",
            "--",
            ";",
            "$()",
            "`",
            "\n",
            "\t",
            "é",
            "",
            "a b",
            "${HOME}",
            "|",
            "&&",
            "*",
            "?",
            "\\",
            "\"",
            "'",
        ];
        for _ in 0..100 {
            let mut argv = vec![String::from("/bin/echo")];
            for _ in 0..1 + next() % 3 {
                argv.push(pieces[next() % pieces.len()].to_owned());
            }
            let cfg = sh_config(sb.clone(), root.clone());
            let _ = run(&argv, &cfg);
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn stdin_piped_when_provided() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut cfg = sh_config(sb, root);
        cfg.stdin = Some(b"hello-stdin\n".to_vec());
        let argv = vec![String::from("/bin/cat")];
        let out = run(&argv, &cfg).expect("cat runs");
        assert_eq!(out.stdout, b"hello-stdin\n");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn stdin_null_by_default() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let cfg = sh_config(sb, root);
        assert!(cfg.stdin.is_none());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn sigterm_ignored_escalates_to_sigkill() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut cfg = sh_config(sb, root);
        cfg.timeout = Duration::from_secs(5);
        // Ignores SIGTERM; only SIGKILL ends it.
        let argv = vec![
            String::from("/bin/sh"),
            String::from("-c"),
            String::from("trap '' TERM; sleep 60"),
        ];
        let start = Instant::now();
        let err = run(&argv, &cfg).expect_err("must time out");
        assert!(
            matches!(err, TerminalError::Timeout { .. }),
            "want Timeout, got {err}"
        );
        assert!(start.elapsed() < Duration::from_secs(12));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ansi_escapes_stripped() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let cfg = sh_config(sb, root);
        let argv = vec![
            String::from("/usr/bin/printf"),
            String::from("\\033[31mred\\033[0m plain"),
        ];
        let out = run(&argv, &cfg).expect("printf runs");
        assert_eq!(out.stdout, b"red plain");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn control_chars_sanitized() {
        assert_eq!(
            sanitize_controls(b"a\x01b\x7Fc\td\ne"),
            "a\u{fffd}b\u{fffd}c\td\ne".as_bytes()
        );
        assert_eq!(strip_ansi(b"\x1b]0;title\x07ok"), b"ok");
    }

    #[test]
    fn secrets_redacted_in_output() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let cfg = sh_config(sb, root);
        // secret-scan: allow — fake credential fixtures below.
        let argv = vec![
            String::from("/bin/echo"),
            String::from("key=AKIAIOSFODNN7EXAMPLE secret=hunter2"), // secret-scan: allow
        ];
        let out = run(&argv, &cfg).expect("echo runs");
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            !text.contains("AKIAIOSFODNN7EXAMPLE"), // secret-scan: allow
            "token leaked: {text}"
        );
        assert!(!text.contains("hunter2"), "secret leaked: {text}");
        assert!(text.contains("[REDACTED]"));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn grandchild_killed_with_group() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut cfg = sh_config(sb, root.clone());
        cfg.timeout = Duration::from_secs(4);
        // Parent shell plus a grandchild sleep share one process group.
        let argv = vec![
            String::from("/bin/sh"),
            String::from("-c"),
            String::from("touch started; sleep 60"),
        ];
        let start = Instant::now();
        let err = run(&argv, &cfg).expect_err("must time out");
        assert!(matches!(err, TerminalError::Timeout { .. }));
        assert!(start.elapsed() < Duration::from_secs(9));
        // The grandchild ran (marker exists) yet the call returned: the
        // whole group was killed instead of orphaning the sleeper.
        assert!(root.join("started").exists());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn daemon_subshell_killed_with_group() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut cfg = sh_config(sb, root.clone());
        cfg.timeout = Duration::from_secs(4);
        let argv = vec![
            String::from("/bin/sh"),
            String::from("-c"),
            String::from("(touch daemon-started; sleep 60)"),
        ];
        let err = run(&argv, &cfg).expect_err("must time out");
        assert!(matches!(err, TerminalError::Timeout { .. }));
        assert!(root.join("daemon-started").exists());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn term_delivered_once_then_kill() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut cfg = sh_config(sb, root.clone());
        cfg.timeout = Duration::from_secs(4);
        // Counts SIGTERM receipts; SIGKILL cannot be counted.
        let argv = vec![
            String::from("/bin/sh"),
            String::from("-c"),
            String::from("trap 'echo termed >> terms.log' TERM; sleep 30"),
        ];
        let err = run(&argv, &cfg).expect_err("must time out");
        assert!(matches!(err, TerminalError::Timeout { .. }));
        let log = fs::read(root.join("terms.log")).unwrap_or_default();
        let count = String::from_utf8_lossy(&log)
            .lines()
            .filter(|l| *l == "termed")
            .count();
        assert_eq!(count, 1, "SIGTERM must be sent exactly once");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn reaped_after_timeout() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut cfg = sh_config(sb, root);
        cfg.timeout = Duration::from_secs(3);
        let argv = vec![String::from("/bin/sleep"), String::from("60")];
        let first = Instant::now();
        assert!(matches!(run(&argv, &cfg), Err(TerminalError::Timeout { .. })));
        let first_elapsed = first.elapsed();
        // A second identical run behaves the same: no wedged state, the
        // first child was reaped instead of lingering as a zombie.
        let second = Instant::now();
        assert!(matches!(run(&argv, &cfg), Err(TerminalError::Timeout { .. })));
        assert!(first_elapsed < Duration::from_secs(9));
        assert!(second.elapsed() < Duration::from_secs(9));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn signal_death_metadata() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let cfg = sh_config(sb, root);
        let argv = vec![
            String::from("/bin/sh"),
            String::from("-c"),
            String::from("kill -TERM $$"),
        ];
        let err = run(&argv, &cfg).expect_err("self-kill must fail");
        assert!(
            matches!(err, TerminalError::Signal { signal: 15, .. }),
            "want SIGTERM metadata, got {err}"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn stdin_early_close_completes() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut cfg = sh_config(sb, root);
        cfg.stdin = Some(vec![b'x'; 1024 * 1024]);
        // head exits after one byte; the writer must not deadlock or panic.
        let argv = vec![
            String::from("/usr/bin/head"),
            String::from("-c"),
            String::from("1"),
        ];
        let out = run(&argv, &cfg).expect("head runs");
        assert_eq!(out.stdout, b"x");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn env_casing_and_duplicate_order() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut cfg = sh_config(sb, root);
        cfg.env = vec![
            ("DUP".to_owned(), "first".to_owned()),
            ("DUP".to_owned(), "second".to_owned()),
            ("Path".to_owned(), "lower".to_owned()),
        ];
        let argv = vec![String::from("/usr/bin/env")];
        let out = run(&argv, &cfg).expect("env runs");
        let text = String::from_utf8_lossy(&out.stdout);
        // Last duplicate wins; keys are case-sensitive.
        assert!(text.lines().any(|l| l == "DUP=second"));
        assert!(!text.lines().any(|l| l == "DUP=first"));
        assert!(text.lines().any(|l| l == "Path=lower"));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn deleted_cwd_fails_typed() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let gone = root.join("gone");
        fs::create_dir_all(&gone).unwrap();
        let cfg = sh_config(sb, gone.clone());
        fs::remove_dir_all(&gone).unwrap();
        let argv = vec![String::from("/bin/echo"), String::from("hi")];
        // Resolve may succeed against a stale handle, but spawn cannot
        // chdir into a deleted directory: a typed error either way.
        assert!(matches!(
            run(&argv, &cfg),
            Err(TerminalError::Cwd(_)) | Err(TerminalError::Spawn(_))
        ));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn nul_in_argv_rejected() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let cfg = sh_config(sb, root);
        let argv = vec![String::from("/bin/echo"), "a\0b".to_owned()];
        assert!(matches!(
            run(&argv, &cfg),
            Err(TerminalError::Spawn(_)) | Err(TerminalError::BadBinary(_))
        ));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn exact_cap_boundary() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut cfg = sh_config(sb, root);
        cfg.max_bytes = 10;
        let argv = vec![String::from("/usr/bin/printf"), String::from("0123456789")];
        let exact = run(&argv, &cfg).expect("printf runs");
        assert_eq!(exact.stdout.len(), 10);
        assert!(!exact.truncated);
        let argv = vec![String::from("/usr/bin/printf"), String::from("0123456789x")];
        let over = run(&argv, &cfg).expect("printf runs");
        assert!(over.truncated);
        assert_eq!(over.stdout.len(), 10);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn large_interleaved_output_bounded() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut cfg = sh_config(sb, root);
        cfg.max_bytes = 4096;
        cfg.timeout = Duration::from_secs(30);
        let argv = vec![
            String::from("/bin/sh"),
            String::from("-c"),
            String::from(
                "i=0; while [ $i -lt 50000 ]; do echo out$i; echo err$i >&2; i=$((i+1)); done",
            ),
        ];
        let out = run(&argv, &cfg).expect("loop runs");
        assert!(out.truncated);
        assert!(out.stdout.len() <= 4096);
        assert!(out.stderr.len() <= 4096);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn timeout_with_partial_output() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut cfg = sh_config(sb, root);
        cfg.timeout = Duration::from_secs(3);
        // Produces output forever; the timeout must fire anyway and the
        // produced bytes must not wedge the drain.
        let argv = vec![
            String::from("/bin/sh"),
            String::from("-c"),
            String::from("while true; do echo tick; done"),
        ];
        let start = Instant::now();
        let err = run(&argv, &cfg).expect_err("must time out");
        assert!(matches!(err, TerminalError::Timeout { .. }), "got {err}");
        assert!(start.elapsed() < Duration::from_secs(10));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn spawn_errors_never_carry_proxy_credentials() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut cfg = sh_config(sb, root);
        cfg.env = vec![(
            "HTTP_PROXY".to_owned(),
            "http://user:s3cret-host@localhost:8080".to_owned(),
        )];
        let argv = vec![String::from("/no/such/binary-hermes-test")];
        let err = run(&argv, &cfg).expect_err("missing binary must fail");
        let text = format!("{err}");
        assert!(!text.contains("s3cret-host"), "proxy secret leaked: {text}");
        assert!(!text.contains("user"), "proxy user leaked: {text}");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn deleted_cwd_mid_run_completes() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let sub = root.join("gone");
        fs::create_dir_all(&sub).unwrap();
        let cfg = sh_config(sb, sub.clone());
        // Delete the cwd after spawn was configured; Unix keeps the
        // open directory handle working for the already-started child.
        let argv = vec![String::from("/bin/sleep"), String::from("1")];
        fs::remove_dir_all(&sub).unwrap();
        // Either the resolve raced ahead (Ok) or spawn failed on the
        // missing directory (typed Spawn): both are acceptable, a panic
        // or hang is not.
        let start = Instant::now();
        let _ = run(&argv, &cfg);
        assert!(start.elapsed() < Duration::from_secs(10));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn sigkill_death_metadata() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let cfg = sh_config(sb, root);
        let argv = vec![
            String::from("/bin/sh"),
            String::from("-c"),
            String::from("kill -KILL $$"),
        ];
        let err = run(&argv, &cfg).expect_err("self-kill must fail");
        assert!(
            matches!(err, TerminalError::Signal { signal: 9, .. }),
            "want SIGKILL metadata, got {err}"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn truncation_cuts_mid_line() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut cfg = sh_config(sb, root);
        cfg.max_bytes = 10;
        // One 100-byte line, no newline: the cap cuts inside the line and
        // flags truncation; there is no line to complete.
        let argv = vec![
            String::from("/usr/bin/printf"),
            String::from(&"x".repeat(100)),
        ];
        let out = run(&argv, &cfg).expect("printf runs");
        assert!(out.truncated);
        assert_eq!(out.stdout, b"xxxxxxxxxx");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn transcript_captures_with_caps() {
        // Task 321: every recorded call keeps redacted command, outcome,
        // and capped output; the transcript holds at most the cap.
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let cfg = sh_config(sb, root);
        let mut t = Transcript::new();
        let argv = vec![String::from("/bin/echo"), String::from("hi")];
        run_recorded(&argv, &cfg, &mut t).expect("echo runs");
        assert_eq!(t.entries().len(), 1);
        assert_eq!(t.evicted(), 0);
        let e = &t.entries()[0];
        assert_eq!(e.command, "/bin/echo (1 args)");
        assert_eq!(e.code, Some(0));
        assert_eq!(e.error, None);
        assert!(!e.truncated);
        // Failures record the kind, not the output.
        let bad = vec![String::from("/nonexistent-binary-xyz")];
        assert!(run_recorded(&bad, &cfg, &mut t).is_err());
        assert_eq!(t.entries().len(), 2);
        assert_eq!(t.entries()[1].error.as_deref(), Some("bad-binary"));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn transcript_evicts_oldest_first() {
        // The cap bounds memory; the evicted count says how much history
        // was dropped.
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let cfg = sh_config(sb, root);
        let mut t = Transcript::new();
        for i in 0..(MAX_TRANSCRIPT_ENTRIES + 5) {
            let argv = vec![String::from("/bin/echo"), format!("n{i}")];
            run_recorded(&argv, &cfg, &mut t).expect("echo runs");
        }
        assert_eq!(t.entries().len(), MAX_TRANSCRIPT_ENTRIES);
        assert_eq!(t.evicted(), 5);
        // Oldest evicted first: the first kept entry is n5.
        assert!(t.entries()[0].stdout.starts_with(b"n5\n"));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn transcript_redacts_secrets() {
        // Task 322: token-shaped output is masked at capture; argument
        // bytes are never stored at all.
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let cfg = sh_config(sb, root);
        let mut t = Transcript::new();
        let secret = format!("sk-{}", "A".repeat(20));
        let argv = vec![String::from("/bin/echo"), secret.clone()];
        run_recorded(&argv, &cfg, &mut t).expect("echo runs");
        let rendered = t.render();
        assert!(!rendered.contains(&secret), "secret leaked: {rendered}");
        assert!(rendered.contains("[REDACTED]"), "mask marker missing");
        assert!(!rendered.contains(&secret[3..]), "arg bytes leaked");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn transcript_replay_is_deterministic() {
        // Task 323: the same call sequence renders byte-identically.
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let run_two = |t: &mut Transcript| {
            let cfg = sh_config(sb.clone(), root.clone());
            run_recorded(&[String::from("/bin/echo"), String::from("one")], &cfg, t).unwrap();
            run_recorded(&[String::from("/bin/false-x")], &cfg, t).unwrap_err();
        };
        let mut a = Transcript::new();
        run_two(&mut a);
        let mut b = Transcript::new();
        run_two(&mut b);
        assert_eq!(a.render(), b.render());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn transcript_schema_snapshot() {
        // Task 324: the rendering format is pinned, field by field.
        let mut t = Transcript::new();
        t.push(TranscriptEntry {
            command: "/bin/echo (1 args)".to_owned(),
            code: Some(0),
            error: None,
            stdout: b"hi\n".to_vec(),
            stderr: Vec::new(),
            truncated: false,
        });
        t.push(TranscriptEntry {
            command: "/bin/sleep (1 args)".to_owned(),
            code: None,
            error: Some("timeout".to_owned()),
            stdout: Vec::new(),
            stderr: Vec::new(),
            truncated: true,
        });
        assert_eq!(
            t.render(),
            "$ /bin/echo (1 args)\nexit 0\nout: hi\nerr: \n\
             $ /bin/sleep (1 args)\nerror timeout\nout: \n[truncated]\nerr: \n"
        );
    }

    #[test]
    fn env_block_cap_rejects_huge_env() {
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut cfg = sh_config(sb, root);
        cfg.env = vec![("BIG".to_owned(), "y".repeat(70 * 1024))];
        let argv = vec![String::from("/usr/bin/true")];
        assert!(matches!(run(&argv, &cfg), Err(TerminalError::Spawn(_))));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn error_table() {
        // Task 456: every failure class, one row each.
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let run_with = |argv: Vec<String>, cwd: PathBuf, timeout: Duration| {
            let mut cfg = sh_config(sb.clone(), cwd);
            cfg.timeout = timeout;
            run(&argv, &cfg)
        };
        let rows: Vec<(Vec<String>, PathBuf, Duration, &str)> = vec![
            (vec![], root.clone(), Duration::from_secs(5), "EmptyArgv"),
            (
                vec![String::from("/bin/echo")],
                PathBuf::from("/etc"),
                Duration::from_secs(5),
                "Cwd",
            ),
            (
                vec![String::from("/nonexistent-binary-xyz")],
                root.clone(),
                Duration::from_secs(5),
                "BadBinary",
            ),
            (
                vec![String::from("/bin/echo"), "a\0b".to_owned()],
                root.clone(),
                Duration::from_secs(5),
                "Spawn",
            ),
            (
                vec![String::from("/bin/sleep"), String::from("30")],
                root.clone(),
                Duration::from_millis(200),
                "Timeout",
            ),
            (
                vec![
                    String::from("/bin/sh"),
                    String::from("-c"),
                    String::from("kill -TERM $$"),
                ],
                root.clone(),
                Duration::from_secs(5),
                "Signal",
            ),
            (
                vec![String::from("/usr/bin/false")],
                root.clone(),
                Duration::from_secs(5),
                "NonZero",
            ),
        ];
        for (argv, cwd, timeout, want) in rows {
            let got = match run_with(argv, cwd, timeout) {
                Err(TerminalError::EmptyArgv) => "EmptyArgv",
                Err(TerminalError::Cwd(_)) => "Cwd",
                Err(TerminalError::BadBinary(_)) => "BadBinary",
                Err(TerminalError::Spawn(_)) => "Spawn",
                Err(TerminalError::Timeout { .. }) => "Timeout",
                Err(TerminalError::Signal { .. }) => "Signal",
                Err(TerminalError::NonZero { .. }) => "NonZero",
                Ok(_) => "Ok",
            };
            assert_eq!(got, want);
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn denied_spawn_never_runs() {
        // Task 721: terminal composes with the guard — a denied cwd means
        // no process starts, so the marker a child would create is absent.
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let marker = root.join("pwned");
        let mut cfg = sh_config(sb, PathBuf::from("/etc"));
        let argv = vec![
            String::from("/bin/sh"),
            String::from("-c"),
            format!("touch {}", marker.display()),
        ];
        assert!(matches!(run(&argv, &cfg), Err(TerminalError::Cwd(_))));
        assert!(!marker.exists(), "denied spawn must not run");
        // Same for a traversal cwd: denied before exec.
        cfg.cwd = PathBuf::from("../escape");
        assert!(matches!(run(&argv, &cfg), Err(TerminalError::Cwd(_))));
        assert!(!marker.exists(), "denied spawn must not run");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn concurrent_sessions_isolated_output() {
        // O1P 251: two concurrent calls are independent OS processes with no
        // shared state; each output must contain only its own marker.
        let (dir_a, sb_a) = test_sandbox();
        let (dir_b, sb_b) = test_sandbox();
        let root_a = sb_a.root().to_path_buf();
        let root_b = sb_b.root().to_path_buf();
        let cfg_a = sh_config(sb_a, root_a);
        let cfg_b = sh_config(sb_b, root_b);
        let run_marker = |cfg: TerminalConfig, marker: &'static str| {
            std::thread::spawn(move || {
                let argv = vec![String::from("/bin/echo"), marker.to_owned()];
                run(&argv, &cfg).expect("echo runs")
            })
        };
        let ha = run_marker(cfg_a, "session-alpha");
        let hb = run_marker(cfg_b, "session-beta");
        let (a, b) = (ha.join().expect("join a"), hb.join().expect("join b"));
        assert_eq!(a.code, Some(0));
        assert_eq!(b.code, Some(0));
        let ta = String::from_utf8_lossy(&a.stdout).into_owned();
        let tb = String::from_utf8_lossy(&b.stdout).into_owned();
        assert!(ta.contains("session-alpha"), "own marker missing: {ta}");
        assert!(
            !ta.contains("session-beta"),
            "cross-talk in session a: {ta}"
        );
        assert!(tb.contains("session-beta"), "own marker missing: {tb}");
        assert!(
            !tb.contains("session-alpha"),
            "cross-talk in session b: {tb}"
        );
        fs::remove_dir_all(&dir_a).ok();
        fs::remove_dir_all(&dir_b).ok();
    }

    #[test]
    fn no_resize_no_redraw_piped_session() {
        // O1P 252: sessions have no terminal and no resize/redraw protocol —
        // a piped child observes no size, so nothing can redraw. The only
        // bounded redraw surface is the transcript, capped at
        // MAX_TRANSCRIPT_ENTRIES.

    fn rewrite_sequences_never_reach_the_model() {
        // O1P 254: cursor-up, cursor-addressing, and erase-line sequences
        // rewrite earlier lines in a real terminal. They never reach the
        // model: every CSI/OSC sequence is stripped before sanitizing.
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let cfg = sh_config(sb, root);
        let argv = vec![
            String::from("/bin/sh"),
            String::from("-c"),
            String::from("printf '%s|%s' \"$COLUMNS\" \"$LINES\""),
        ];
        let out = run(&argv, &cfg).expect("sh runs");
        assert_eq!(out.code, Some(0));
        let text = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            text, "|",
            "piped session must expose no terminal size: {text}"
        );
        // The bounded redraw surface: render() replays at most
        // MAX_TRANSCRIPT_ENTRIES entries no matter how many calls ran.
        let mut t = Transcript::new();
        let echo = vec![String::from("/bin/echo"), String::from("tick")];
        for _ in 0..(MAX_TRANSCRIPT_ENTRIES + 3) {
            run_recorded(&echo, &cfg, &mut t).expect("echo runs");
        }
        let render = t.render();
        let blocks = render.matches("\n$ ").count() + 1;
        assert_eq!(blocks, MAX_TRANSCRIPT_ENTRIES, "redraw must stay capped");
        assert_eq!(t.evicted(), 3);

            String::from("printf 'line1\\033[2A\\033[4;1H\\033[2Kline2\\033]0;t\\007\\r'"),
        ];
        let out = run(&argv, &cfg).expect("printf runs");
        assert_eq!(out.code, Some(0));
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(!text.contains('\u{1b}'), "ESC byte survived: {text:?}");
        for seq in ["[2A", "[4;1H", "[2K", "]0;"] {
            assert!(!text.contains(seq), "rewrite sequence {seq} survived: {text:?}");
        }
        assert!(text.contains("line1"), "visible text lost: {text:?}");
        assert!(text.contains("line2"), "visible text lost: {text:?}");
        assert!(!text.contains('\r'), "CR survived: {text:?}");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rapid_burst_bounded_and_prompt() {
        // O1P 253 (backpressure side): a burst far past both the pipe buffer
        // and the cap must not deadlock the child. The drain keeps reading
        // into the void, so the child never blocks forever and the call
        // finishes promptly with capped output on both streams.
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut cfg = sh_config(sb, root);
        cfg.max_bytes = 4096;
        cfg.timeout = Duration::from_secs(20);
        // 128 KiB per stream, generated inside the child: a burst this size
        // exceeds both the pipe buffer and the cap, without a giant argv
        // (Linux rejects a single argument at MAX_ARG_STRLEN).
        let argv = vec![
            String::from("/bin/sh"),
            String::from("-c"),
            String::from(
                "tr '\\000' 'x' </dev/zero | head -c 131072; \
                 tr '\\000' 'x' </dev/zero | head -c 131072 >&2",
            ),
        ];
        let start = Instant::now();
        let out = run(&argv, &cfg).expect("burst must drain, not deadlock");
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "backpressure stalled the drain"
        );
        assert_eq!(out.code, Some(0));
        assert!(out.truncated);
        assert!(
            out.stdout.len() <= 4096,
            "stdout unbounded: {}",
            out.stdout.len()
        );
        assert!(
            out.stderr.len() <= 4096,
            "stderr unbounded: {}",
            out.stderr.len()
        );

    fn killed_session_cleans_up_and_is_reusable() {
        // O1P 255: a killed session leaves no process behind — the whole
        // group is reaped — and the next call in the same sandbox runs
        // immediately: no lock, no orphan, no residue.
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let pidfile = root.join("pid");
        let mut cfg = sh_config(sb, root.clone());
        cfg.timeout = Duration::from_millis(300);
        let argv = vec![
            String::from("/bin/sh"),
            String::from("-c"),
            format!("echo $$ > '{}'; exec sleep 30", pidfile.display()),
        ];
        assert!(matches!(run(&argv, &cfg), Err(TerminalError::Timeout { .. })));
        // The recorded pid must be gone: group killed, child reaped.
        let pid: i32 = fs::read_to_string(&pidfile)
            .expect("child wrote its pid")
            .trim()
            .parse()
            .expect("pid parses");
        assert_eq!(unsafe { libc::kill(pid, 0) }, -1, "child still alive");
        // Reusable: the very next call in the same sandbox runs normally.
        let argv = vec![String::from("/bin/echo"), String::from("again")];
        let out = run(&argv, &cfg).expect("session reusable after kill");
        assert_eq!(out.code, Some(0));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn endless_burst_ends_typed_timeout() {
        // O1P 253 (typed error side): a burst that never stops must end in
        // the typed Timeout error: both streams flooded, the group killed,
        // no hang and no panic.
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let mut cfg = sh_config(sb, root);
        cfg.timeout = Duration::from_millis(500);
        let argv = vec![
            String::from("/bin/sh"),
            String::from("-c"),
            String::from(
                "i=0; while :; do printf '%032d' \"$i\"; printf '%032d' \"$i\" >&2; i=$((i+1)); done",
            ),
        ];
        let start = Instant::now();
        let err = run(&argv, &cfg).expect_err("endless burst must time out");
        assert!(matches!(err, TerminalError::Timeout { .. }), "got {err}");
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "kill must be prompt"
        );

    fn multiplex_state_table() {
        // O1P 256: the multiplex model pinned as a table. Concurrent calls
        // are independent OS processes: same-sandbox calls stay isolated,
        // two writers to one file leave one whole payload (like any two
        // processes; write_expected adds stale-checking), and the only
        // shared surface, the transcript, stays under its entry cap.
        let (dir, sb) = test_sandbox();
        let root = sb.root().to_path_buf();
        let cfg = sh_config(sb.clone(), root.clone());
        // Row 1: same sandbox, two concurrent calls, isolated output.
        let argv_a = vec![String::from("/bin/echo"), String::from("alpha")];
        let argv_b = vec![String::from("/bin/echo"), String::from("beta")];
        let (ra, rb) = std::thread::scope(|s| {
            let a = s.spawn(|| run(&argv_a, &cfg));
            let b = s.spawn(|| run(&argv_b, &cfg));
            (a.join().unwrap().expect("a runs"), b.join().unwrap().expect("b runs"))
        });
        assert_eq!(ra.code, Some(0));
        assert_eq!(rb.code, Some(0));
        assert_eq!(ra.stdout, b"alpha\n");
        assert_eq!(rb.stdout, b"beta\n");
        // Row 2: two concurrent writers, one file: a whole payload wins,
        // never a torn mix of both.
        let file = root.join("shared.txt");
        let cmd_a = format!("printf '%s' payloadA > '{}'", file.display());
        let cmd_b = format!("printf '%s' payloadB > '{}'", file.display());
        std::thread::scope(|s| {
            let a = s.spawn(|| run(&[String::from("/bin/sh"), String::from("-c"), cmd_a], &cfg));
            let b = s.spawn(|| run(&[String::from("/bin/sh"), String::from("-c"), cmd_b], &cfg));
            a.join().unwrap().expect("writer a runs");
            b.join().unwrap().expect("writer b runs");
        });
        let bytes = fs::read(&file).expect("file written");
        assert!(bytes == b"payloadA" || bytes == b"payloadB", "torn write: {bytes:?}");
        // Row 3: the transcript below its cap records every call, evicts
        // nothing (the past-cap eviction row lives in its own test).
        let mut t = Transcript::new();
        for i in 0..3 {
            let argv = vec![String::from("/bin/echo"), format!("row{i}")];
            run_recorded(&argv, &cfg, &mut t).expect("echo runs");
        }
        assert_eq!(t.entries().len(), 3);
        assert_eq!(t.evicted(), 0);
        fs::remove_dir_all(&dir).ok();
    }
}
