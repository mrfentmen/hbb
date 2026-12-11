//! Parity port of `terminal_backends/local.py` @ a6d60ed — the host-local
//! execution environment.
//!
//! Every command runs through a real `bash` subprocess in its own session.
//! A login-shell snapshot (`export -p` plus functions/aliases) is published
//! atomically with `mktemp` + `mv -f`; later commands source that snapshot so
//! exported state persists, and a stdout marker carries `pwd` back to Rust.
//! Timeouts kill the whole process group and keep the partial output.
//!
//! Documented divergence: the upstream module's secret hand-off FDs,
//! systemd transient scopes and Windows/MSYS branches live in their own
//! ledger rows; this module owns the POSIX command/snapshot core.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::os::unix::process::CommandExt;

/// Default per-command timeout, matching upstream `BaseEnvironment(timeout=60)`.
pub const DEFAULT_TIMEOUT_SECS: u64 = 60;

/// Result of one `LocalEnvironment::execute` call.
#[derive(Debug)]
pub struct ExecResult {
    /// Captured stdout followed by stderr, with the cwd marker removed.
    pub output: String,
    /// Process exit code, or 124 when the deadline fired.
    pub returncode: i32,
    /// `pwd -P` observed from the command, when the marker was present.
    pub cwd: Option<PathBuf>,
}

fn nonce() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
        ^ (std::process::id() as u128) << 64
}

/// Quote a path so the shell receives it as one literal word.
pub fn quote_bash_path(path: &str) -> String {
    format!("'{}'", path.replace('\'', "'\\''"))
}

/// Quote a `cd` target, preserving `~` expansion like upstream.
pub fn quote_cwd_for_cd(cwd: &str) -> String {
    if cwd == "~" {
        "~".to_string()
    } else if cwd == "~/" {
        "$HOME".to_string()
    } else if let Some(rest) = cwd.strip_prefix("~/") {
        format!("$HOME/{}", quote_bash_path(rest))
    } else {
        quote_bash_path(cwd)
    }
}

/// Resolve the init files the login snapshot should source.
pub fn resolve_shell_init_files(
    home: &Path,
    explicit: &[String],
    auto_bashrc: bool,
) -> Vec<String> {
    let candidates: Vec<String> = if !explicit.is_empty() {
        explicit.to_vec()
    } else if auto_bashrc {
        [".profile", ".bash_profile", ".bashrc"]
            .iter()
            .map(|name| home.join(name).to_string_lossy().into_owned())
            .collect()
    } else {
        Vec::new()
    };
    candidates
        .into_iter()
        .filter(|path| Path::new(path).is_file())
        .collect()
}

/// Guard each init file so a missing/broken rc cannot abort the bootstrap.
pub fn prepend_shell_init(command: &str, files: &[String]) -> String {
    if files.is_empty() {
        return command.to_string();
    }
    let sources = files.iter().map(|path| {
        let safe = path.replace('\'', "'\\''");
        format!("[ -r '{safe}' ] && . '{safe}' 2>/dev/null || true")
    });
    std::iter::once("set +e".to_string())
        .chain(sources)
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
        + command
}

fn split_marker(output: &str, marker: &str) -> (Option<String>, String) {
    let mut found = None;
    let mut kept = String::new();
    for line in output.split_inclusive('\n') {
        let trimmed = line.trim_end_matches('\n');
        if let Some(inner) = trimmed.strip_prefix(marker) {
            if let Some(value) = inner.strip_suffix(marker) {
                found = Some(value.to_string());
                continue;
            }
        }
        kept.push_str(line);
    }
    (found, kept)
}

#[derive(Debug)]
pub struct LocalEnvironment {
    cwd: PathBuf,
    timeout: Duration,
    persistent: bool,
    env: HashMap<String, String>,
    temp_dir: PathBuf,
    snapshot: PathBuf,
    cwd_marker: String,
    snapshot_ready: bool,
    prefer_nonlogin: bool,
}

impl LocalEnvironment {
    /// Build an environment and capture its login snapshot.
    pub fn new(cwd: impl AsRef<Path>, timeout_secs: u64) -> Self {
        Self::with_env(cwd, timeout_secs, HashMap::new(), true)
    }

    /// Build with explicit backend env and persistence, as upstream
    /// `LocalEnvironment(cwd=, timeout=, env=, persistent=)`.
    pub fn with_env(
        cwd: impl AsRef<Path>,
        timeout_secs: u64,
        env: HashMap<String, String>,
        persistent: bool,
    ) -> Self {
        let temp_dir = Self::resolve_temp_dir(&env);
        let id = nonce();
        let cwd = Self::resolve_initial_cwd(cwd.as_ref());
        let mut this = Self {
            cwd,
            timeout: Duration::from_secs(timeout_secs.max(1)),
            persistent,
            env,
            temp_dir: temp_dir.clone(),
            snapshot: temp_dir.join(format!("hermes-snap-{id:x}.sh")),
            cwd_marker: format!("__HERMES_CWD_{id:x}__"),
            snapshot_ready: false,
            prefer_nonlogin: false,
        };
        this.init_session();
        this
    }

    /// Precedence: TERMINAL_TEMP_DIR, TMPDIR/TMP/TEMP, then the system temp
    /// directory (the Hermes cache fallback is owned by another ledger row).
    fn resolve_temp_dir(env: &HashMap<String, String>) -> PathBuf {
        for key in ["TERMINAL_TEMP_DIR", "TMPDIR", "TMP", "TEMP"] {
            let candidate = env.get(key).cloned().or_else(|| std::env::var(key).ok());
            if let Some(candidate) = candidate {
                let path = Path::new(&candidate);
                if path.is_absolute() && (key != "TERMINAL_TEMP_DIR" || path.is_dir()) {
                    return path.to_path_buf();
                }
            }
        }
        std::env::temp_dir()
    }

    fn resolve_initial_cwd(cwd: &Path) -> PathBuf {
        if cwd.as_os_str().is_empty() || !cwd.is_dir() {
            std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"))
        } else {
            cwd.to_path_buf()
        }
    }

    /// Shell-safe writable directory used for the snapshot files.
    pub fn get_temp_dir(&self) -> &Path {
        &self.temp_dir
    }

    /// Path of the current session snapshot (private, 0600).
    pub fn snapshot_path(&self) -> &Path {
        &self.snapshot
    }

    /// Per-instance stdout marker used to carry `pwd` back to Rust.
    pub fn cwd_marker(&self) -> &str {
        &self.cwd_marker
    }

    /// Whether commands should source the captured snapshot.
    pub fn snapshot_ready(&self) -> bool {
        self.snapshot_ready
    }

    /// Login bootstrap that publishes the snapshot atomically and restores cwd.
    pub fn snapshot_bootstrap_script(&self) -> String {
        let snap = quote_bash_path(&self.snapshot.to_string_lossy());
        let tmp = quote_bash_path(
            &self
                .temp_dir
                .join(format!("{}.tmp.XXXXXX", self.snapshot.display()))
                .to_string_lossy(),
        );
        let cwd = quote_cwd_for_cd(&self.cwd.to_string_lossy());
        format!(
            "umask 077\n\
             __hermes_snap_tmp=$(mktemp {tmp}) || exit 1\n\
             export -p >| \"$__hermes_snap_tmp\"\n\
             __hermes_fns=$(declare -F | awk '{{print $3}}' | grep -vE '^_[^_]') || true\n\
             [ -n \"$__hermes_fns\" ] && declare -f $__hermes_fns >> \"$__hermes_snap_tmp\" 2>/dev/null || true\n\
             alias -p >> \"$__hermes_snap_tmp\"\n\
             echo 'shopt -s expand_aliases' >> \"$__hermes_snap_tmp\"\n\
             echo 'set +e' >> \"$__hermes_snap_tmp\"\n\
             echo 'set +u' >> \"$__hermes_snap_tmp\"\n\
             mv -f \"$__hermes_snap_tmp\" {snap} || rm -f \"$__hermes_snap_tmp\"\n\
             builtin cd -- {cwd} 2>/dev/null || true\n\
             printf '%s\\n' '{m}'{cwd}'{m}'",
            m = self.cwd_marker
        )
    }

    /// Full per-command bash script: source snapshot, cd, run, re-dump,
    /// emit the cwd marker, and exit with the command's own status.
    pub fn wrap_command(&self, command: &str, cwd: &Path) -> String {
        let snap = quote_bash_path(&self.snapshot.to_string_lossy());
        let tmp = quote_bash_path(
            &self
                .temp_dir
                .join(format!("{}.tmp.XXXXXX", self.snapshot.display()))
                .to_string_lossy(),
        );
        let quoted_cwd = quote_cwd_for_cd(&cwd.to_string_lossy());
        let escaped = command.replace('\'', "'\\''");
        let mut parts: Vec<String> = Vec::new();
        if self.snapshot_ready {
            parts.push(format!("source {snap} >/dev/null 2>&1 || true"));
        }
        parts.extend([
            "export AI_AGENT=\"${AI_AGENT:-hermes-agent}\" HERMES_AGENT=\"${HERMES_AGENT:-true}\""
                .into(),
            "export GIT_PAGER=\"${GIT_PAGER:-cat}\" PAGER=\"${PAGER:-cat}\"".into(),
            format!("builtin cd -- {quoted_cwd} 2>/dev/null || exit 126"),
            format!("eval '{escaped}'"),
            "__hermes_ec=$?".into(),
            "umask 077".into(),
        ]);
        if self.snapshot_ready && self.persistent {
            parts.push(format!(
                "__hermes_snap_tmp=$(mktemp {tmp}) && {{ export -p >| \"$__hermes_snap_tmp\" && mv -f \"$__hermes_snap_tmp\" {snap}; }} 2>/dev/null || rm -f \"$__hermes_snap_tmp\" 2>/dev/null || true"
            ));
        }
        parts.push(format!(
            "printf '%s\\n' '{m}'\"$(pwd -P)\"'{m}'",
            m = self.cwd_marker
        ));
        parts.push("exit $__hermes_ec".into());
        parts.join("\n")
    }

    fn spawn_bash(&self, script: &str, login: bool) -> std::io::Result<std::process::Child> {
        let mut cmd = Command::new("bash");
        if login {
            cmd.arg("-l");
        }
        cmd.arg("-c").arg(script);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .current_dir(&self.cwd);
        for (key, value) in &self.env {
            cmd.env(key, value);
        }
        #[cfg(unix)]
        {
            cmd.pre_exec(|| {
                if libc::setpgid(0, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        cmd.spawn()
    }

    fn collect(mut child: std::process::Child, timeout: Duration) -> (String, i32) {
        let pid = child.id();
        let mut stdout = child.stdout.take().expect("stdout pipe");
        let mut stderr = child.stderr.take().expect("stderr pipe");
        let stdout_thread = std::thread::spawn(move || {
            let mut buf = String::new();
            let _ = stdout.read_to_string(&mut buf);
            buf
        });
        let stderr_thread = std::thread::spawn(move || {
            let mut buf = String::new();
            let _ = stderr.read_to_string(&mut buf);
            buf
        });
        let done = Arc::new(AtomicBool::new(false));
        let watch_done = done.clone();
        #[cfg(unix)]
        let watcher = std::thread::spawn(move || {
            let deadline = Instant::now() + timeout;
            while !watch_done.load(Ordering::Relaxed) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            if !watch_done.load(Ordering::Relaxed) {
                unsafe {
                    libc::killpg(pid as i32, libc::SIGTERM);
                    std::thread::sleep(Duration::from_millis(100));
                    libc::killpg(pid as i32, libc::SIGKILL);
                }
            }
        });
        #[cfg(not(unix))]
        let watcher = std::thread::spawn(move || {
            while !watch_done.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let status = child.wait().ok();
        done.store(true, Ordering::Relaxed);
        let _ = watcher.join();
        let mut output = stdout_thread.join().unwrap_or_default();
        output.push_str(&stderr_thread.join().unwrap_or_default());
        let timed_out = status
            .as_ref()
            .map(|s| !s.success() && s.code().is_none())
            .unwrap_or(false);
        let code = status
            .as_ref()
            .and_then(|s| s.code())
            .unwrap_or_else(|| if status.is_some() { 128 } else { -1 });
        (
            if timed_out && code != 124 {
                format!(
                    "{output}\n[Command timed out after {}s]\n",
                    timeout.as_secs()
                )
            } else {
                output
            },
            if timed_out { 124 } else { code },
        )
    }

    /// Capture the login environment once. On failure, fall back to a
    /// non-login probe exactly as upstream does.
    pub fn init_session(&mut self) {
        let script = self.snapshot_bootstrap_script();
        match self.spawn_bash(&script, true) {
            Ok(child) => {
                let (output, code) =
                    Self::collect(child, self.timeout.min(Duration::from_secs(15)));
                if code == 0 {
                    if let Some((cwd, _)) = split_marker(&output, &self.cwd_marker) {
                        let path = PathBuf::from(cwd);
                        if path.is_dir() {
                            self.cwd = path;
                        }
                    }
                    self.snapshot_ready = true;
                    return;
                }
            }
            Err(_) => {}
        }
        self.snapshot_ready = false;
        self.prefer_nonlogin = match self.spawn_bash("true", false) {
            Ok(child) => Self::collect(child, Duration::from_secs(5)).1 == 0,
            Err(_) => false,
        };
    }

    /// Parse the last `marker<path>marker` line, strip it from the output and
    /// move the session cwd when the observed directory still exists.
    pub fn parse_cwd_marker(&mut self, output: &mut String) -> Option<PathBuf> {
        let (found, kept) = split_marker(output, &self.cwd_marker);
        *output = kept;
        found
            .map(PathBuf::from)
            .filter(|path| path.is_dir())
            .map(|path| {
                self.cwd = path.clone();
                path
            })
    }

    /// Run one command through the wrapper with a hard deadline.
    pub fn execute(&mut self, command: &str, timeout: Duration) -> std::io::Result<ExecResult> {
        let script = self.wrap_command(command, &self.cwd);
        let login = !self.snapshot_ready && !self.prefer_nonlogin;
        let child = self.spawn_bash(&script, login)?;
        let (mut output, returncode) = Self::collect(child, timeout);
        let cwd = self.parse_cwd_marker(&mut output);
        Ok(ExecResult {
            output,
            returncode,
            cwd,
        })
    }

    /// Remove this session's snapshot and any `mktemp` leftovers.
    pub fn cleanup(&self) {
        let prefix = format!("{}.tmp.", self.snapshot.display());
        if let Ok(entries) = fs::read_dir(&self.temp_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with(&prefix) {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        let _ = fs::remove_file(&self.snapshot);
    }
}

#[cfg(unix)]
#[test]
fn snapshot_file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let env = [( "TERMINAL_TEMP_DIR".to_string(), dir.path().to_string_lossy().into_owned())]
        .into_iter()
        .collect();
    let session = LocalEnvironment::with_env(dir.path(), 10, env, true);
    assert!(session.snapshot_ready());
    let mode = fs::metadata(session.snapshot_path()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}
