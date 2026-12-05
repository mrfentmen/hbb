//! Terminal tool: run argv directly, never through a shell.
//!
//! The model supplies argv; the first element is the binary and the rest
//! are literal arguments. No shell string is ever built, so metacharacters
//! (`;`, `$()`, backticks, …) pass through as plain argument bytes.
//!
//! Process groups: on Unix the child becomes a session leader before exec,
//! so a timeout kills the whole tree with `killpg`, not just the parent.

use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::guard::{ApprovalMeta, GuardError, Risk, Sandbox};

/// Default per-stream output cap (256 KiB). Reports truncation past it.
pub const DEFAULT_MAX_BYTES: u64 = 256 * 1024;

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
                write!(f, "terminal: binary not found: {}", p.display())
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

/// Approval metadata: redacted command, Execute risk, deny default.
pub fn approval(argv: &[String]) -> ApprovalMeta {
    ApprovalMeta {
        summary: format!("run {}", redacted_cmd(argv)),
        risk: Risk::Execute,
    }
}

/// Run `argv` directly (no shell) under `config`. Returns capped output on
/// success; non-zero exit, timeout, and signal are typed errors.
pub fn run(argv: &[String], config: &TerminalConfig) -> Result<TerminalOutput, TerminalError> {
    if argv.is_empty() {
        return Err(TerminalError::EmptyArgv);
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
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());
    // Drop the whole parent environment; copy back only allowlisted names.
    cmd.env_clear();
    for name in &config.inherit_env {
        if let Some(value) = std::env::var_os(name) {
            cmd.env(name, value);
        }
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
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let cap = config.max_bytes;
    let out_handle = std::thread::spawn(move || read_capped(stdout_pipe, cap));
    let err_handle = std::thread::spawn(move || read_capped(stderr_pipe, cap));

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

/// Kill the child's process group (Unix) or the child itself elsewhere,
/// then fall back to killing the parent after a grace period.
fn kill_tree(child: &mut std::process::Child, pid: u32) {
    #[cfg(unix)]
    unsafe {
        libc::killpg(pid as i32, libc::SIGKILL);
    }
    let grace_end = Instant::now() + KILL_GRACE;
    while Instant::now() < grace_end {
        match child.try_wait() {
            Ok(Some(_)) => return,
            _ => std::thread::sleep(POLL_INTERVAL),
        }
    }
    let _ = child.kill();
}

/// Read a pipe to the cap plus one byte to detect truncation.
fn read_capped<R: Read>(pipe: Option<R>, cap: u64) -> (Vec<u8>, bool) {
    let mut buf = Vec::new();
    if let Some(mut p) = pipe {
        let mut limited = p.by_ref().take(cap.saturating_add(1));
        let _ = limited.read_to_end(&mut buf);
    }
    let truncated = buf.len() as u64 > cap;
    buf.truncate(cap as usize);
    (buf, truncated)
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
}
