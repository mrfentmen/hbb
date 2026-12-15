//! Run one git command and return its captured result.
//!
//! PARITY: utils/git.py @ a6d60ed. The caller owns argv hardening, the
//! environment, and which `git` executable to run; this helper only runs it,
//! captures lossy UTF-8, closes stdin, enforces the timeout, and returns a
//! non-zero exit instead of raising.
//!
//! PORT SEAM: Python's `subprocess.run(timeout=...)` maps to a polled
//! `try_wait` with a hard kill. On timeout the child is killed and reaped
//! before `GitError::Timeout` is returned.

use std::collections::HashMap;
use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Default executable name, matching upstream's `git="git"`.
pub const DEFAULT_GIT: &str = "git";

/// Captured result of a git invocation. A non-zero status is data, not an
/// error; only spawn, wait, or timeout failures return [`GitError`].
#[derive(Debug)]
pub struct GitOutput {
    /// Process exit status.
    pub status: ExitStatus,
    /// Standard output decoded as UTF-8 with replacement characters.
    pub stdout: String,
    /// Standard error decoded as UTF-8 with replacement characters.
    pub stderr: String,
}

/// Failure to start or finish the git process.
#[derive(Debug)]
pub enum GitError {
    /// Spawn or wait failed.
    Io(io::Error),
    /// The command exceeded its deadline and was killed.
    Timeout(Duration),
}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GitError::Io(error) => write!(f, "git process failed: {error}"),
            GitError::Timeout(timeout) => {
                write!(
                    f,
                    "git process timed out after {:.3}s",
                    timeout.as_secs_f64()
                )
            }
        }
    }
}

impl std::error::Error for GitError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            GitError::Io(error) => Some(error),
            GitError::Timeout(_) => None,
        }
    }
}

impl From<io::Error> for GitError {
    fn from(error: io::Error) -> Self {
        GitError::Io(error)
    }
}

fn read_all(mut reader: impl Read) -> Vec<u8> {
    let mut bytes = Vec::new();
    let _ = reader.read_to_end(&mut bytes);
    bytes
}

fn join_reader(handle: thread::JoinHandle<Vec<u8>>) -> String {
    let bytes = handle.join().unwrap_or_default();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn reap_and_join(
    child: &mut Child,
    out: thread::JoinHandle<Vec<u8>>,
    err: thread::JoinHandle<Vec<u8>>,
) {
    let _ = child.kill();
    let _ = child.wait();
    let _ = out.join();
    let _ = err.join();
}

/// Run `git *args` with output captured as UTF-8 text and stdin closed.
///
/// A non-zero exit is returned, not raised. A missing executable, a bad
/// `cwd`, or a wait failure returns [`GitError::Io`]; exceeding `timeout`
/// returns [`GitError::Timeout`] after killing and reaping the child.
///
/// PARITY: `run_git` (utils/git.py).
pub fn run_git(
    args: &[String],
    cwd: Option<&Path>,
    env: Option<&HashMap<String, String>>,
    timeout: Duration,
    git: &str,
) -> Result<GitOutput, GitError> {
    let mut command = Command::new(git);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    if let Some(env) = env {
        command.env_clear();
        command.envs(env);
    }
    let mut child = command.spawn().map_err(GitError::Io)?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| GitError::Io(io::Error::other("git stdout was not piped")))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| GitError::Io(io::Error::other("git stderr was not piped")))?;
    let out_reader = thread::spawn(move || read_all(stdout));
    let err_reader = thread::spawn(move || read_all(stderr));
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return Ok(GitOutput {
                    status,
                    stdout: join_reader(out_reader),
                    stderr: join_reader(err_reader),
                });
            }
            Ok(None) => {}
            Err(error) => {
                reap_and_join(&mut child, out_reader, err_reader);
                return Err(GitError::Io(error));
            }
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            reap_and_join(&mut child, out_reader, err_reader);
            return Err(GitError::Timeout(timeout));
        }
        thread::sleep(Duration::from_millis(10).min(remaining));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn captures_stdout_and_success_status() {
        let out = run_git(
            &args(&["--version"]),
            None,
            None,
            Duration::from_secs(5),
            DEFAULT_GIT,
        )
        .expect("git --version");
        assert!(out.status.success());
        assert!(out.stdout.starts_with("git version"), "{}", out.stdout);
        assert!(out.stderr.is_empty());
    }

    #[test]
    fn non_zero_exit_is_returned_not_raised() {
        let out = run_git(
            &args(&["rev-parse", "--verify", "hbb-no-such-ref-42"]),
            Some(Path::new(env!("CARGO_MANIFEST_DIR"))),
            None,
            Duration::from_secs(5),
            DEFAULT_GIT,
        )
        .expect("git rev-parse runs");
        assert!(!out.status.success());
        assert!(!out.stderr.is_empty());
    }

    #[test]
    fn env_replaces_inherited_environment() {
        let mut env = HashMap::new();
        env.insert("HBB_GIT_TEST".to_string(), "ok".to_string());
        let out = run_git(
            &[],
            None,
            Some(&env),
            Duration::from_secs(5),
            "/usr/bin/env",
        )
        .expect("env runs");
        assert!(out.status.success());
        assert!(out.stdout.contains("HBB_GIT_TEST=ok"));
        assert!(
            !out.stdout.contains("PATH="),
            "PATH should be cleared: {}",
            out.stdout
        );
    }

    #[test]
    fn missing_executable_is_io_error() {
        let error = run_git(
            &args(&["--version"]),
            None,
            None,
            Duration::from_secs(1),
            "hbb-no-such-git-binary",
        )
        .expect_err("missing binary");
        assert!(matches!(error, GitError::Io(_)), "{error:?}");
    }

    #[cfg(unix)]
    #[test]
    fn timeout_kills_the_child() {
        let error = run_git(
            &args(&["-c", "exec sleep 2"]),
            None,
            None,
            Duration::from_millis(50),
            "/bin/sh",
        )
        .expect_err("timeout");
        assert!(matches!(error, GitError::Timeout(_)), "{error:?}");
    }
}
