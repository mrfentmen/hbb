//! Long-lived processes inside a terminal environment, with both stdio pipes open.
//!
//! PARITY: `terminal_backends/environment_processes.py` @ a6d60ed (184 LOC).
//!
//! Upstream `execute` is request/response. A stdio MCP server needs the other
//! shape: start once, keep talking over stdin/stdout, stop when idle. Each
//! environment owns its processes by name; a name means nothing outside the
//! environment that started it. A local backend runs argv directly in its own
//! run environment; a backend with an exec prefix (docker, ssh, plugin) runs
//! the service inside the sandbox and records its pid there, because killing
//! the local client need not stop the service.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python is a mixin on `BaseEnvironment`; here the table, config and
//!   process spawn live on `LongLivedProcesses`. `_spawn_long_lived` and
//!   `_kill_process` are backend overrides upstream; both shapes are selected
//!   by `LongLivedProcessConfig::exec_prefix` here.
//! - The sandbox-side `execute(command, scope=...)` channel is a caller-supplied
//!   closure (`remote_execute`); binding a hosted scope is the caller's job,
//!   since Rust has no `inspect.signature` equivalent to `accepts_scope`.
//! - Upstream's final `release_process_group_once_empty` hands the group back
//!   to Hermes' owner-death supervisor. That supervisor is not in this crate;
//!   the group is signalled and reaped here, with no cgroup to release.
//! - `scope` parameters are omitted throughout: the owning `ScopedEnvironment`
//!   binds them before dispatch in the upstream hosted wrapper.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;

/// Sandbox-side command channel of a backend with an exec prefix. The caller
/// supplies the real transport (docker exec, ssh, plugin API) and binds any
/// hosted scope before the command reaches it.
pub type RemoteExecute = dyn Fn(&str) -> Result<String, String> + Send + Sync;

/// A process inside a sandbox: the sandbox it was started in and its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessRef {
    pub sandbox: String,
    pub name: String,
}

fn closed_pipe() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "long-lived process pipe is closed")
}

/// Shared byte pipe to a child's stdin. Attaching shares the same pipe, as
/// upstream's `ProcessStream.stdin` shares the `Popen.stdin` file object.
#[derive(Clone)]
pub struct SharedStdin {
    inner: Arc<Mutex<Option<ChildStdin>>>,
}

impl SharedStdin {
    fn new(pipe: ChildStdin) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Some(pipe))),
        }
    }

    fn close(&self) {
        self.inner.lock().take();
    }
}

impl Write for SharedStdin {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut guard = self.inner.lock();
        guard.as_mut().ok_or_else(closed_pipe)?.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut guard = self.inner.lock();
        guard.as_mut().ok_or_else(closed_pipe)?.flush()
    }
}

/// Shared byte pipe from a child's stdout.
#[derive(Clone)]
pub struct SharedStdout {
    inner: Arc<Mutex<Option<ChildStdout>>>,
}

impl SharedStdout {
    fn new(pipe: ChildStdout) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Some(pipe))),
        }
    }

    fn close(&self) {
        self.inner.lock().take();
    }
}

impl Read for SharedStdout {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut guard = self.inner.lock();
        guard.as_mut().ok_or_else(closed_pipe)?.read(buf)
    }
}

fn group_of(child: &Child) -> Option<i32> {
    #[cfg(unix)]
    {
        // spawn_owned starts a new session; the group is the leader's pid by
        // construction. Never read it back from a leader that already exited.
        Some(child.id() as i32)
    }
    #[cfg(not(unix))]
    {
        let _ = child;
        None
    }
}

fn status_code(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
    }
    #[cfg(not(unix))]
    {
        status.code().unwrap_or(1)
    }
}

/// An owned child plus the teardown metadata upstream hangs on `Popen`.
struct ManagedProcess {
    child: Child,
    owned_pgid: Option<i32>,
    remote_pidfile: Option<PathBuf>,
    stdin: SharedStdin,
    stdout: SharedStdout,
}

impl ManagedProcess {
    fn poll(&mut self) -> Option<i32> {
        self.child.try_wait().ok().flatten().map(status_code)
    }

    fn is_running(&mut self) -> bool {
        self.child.try_wait().ok().flatten().is_none()
    }

    /// Upstream `_kill_process`: signal the whole owned group first, so a
    /// descendant left behind by an exited leader dies too.
    fn kill(&mut self) {
        #[cfg(unix)]
        {
            if let Some(pgid) = self.owned_pgid {
                if pgid > 1 {
                    // SAFETY: killpg only signals a group we created at spawn.
                    unsafe {
                        libc::killpg(pgid, libc::SIGTERM);
                    }
                    return;
                }
            }
        }
        let _ = self.child.kill();
    }

    /// `Popen.wait(timeout=5)` and the SIGKILL escalation after it.
    fn wait_up_to(&mut self, limit: Duration) -> Option<ExitStatus> {
        let deadline = Instant::now() + limit;
        loop {
            if let Some(status) = self.child.try_wait().ok().flatten() {
                return Some(status);
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// A long-lived process with both stdio pipes open (bytes). `poll` returns the
/// exit status once it has been reaped, `None` while it still runs.
#[derive(Clone)]
pub struct ProcessStream {
    pub process_ref: ProcessRef,
    pub stdin: SharedStdin,
    pub stdout: SharedStdout,
    handle: Arc<Mutex<ManagedProcess>>,
}

impl ProcessStream {
    pub fn poll(&self) -> Option<i32> {
        self.handle.lock().poll()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LongLivedProcessError {
    #[error("a long-lived process named {0:?} is already running; attach to it")]
    AlreadyRunning(String),
    #[error("long-lived process {name:?} has an empty argv")]
    EmptyArgv { name: String },
    #[error("failed to spawn long-lived process {name:?}")]
    Spawn {
        name: String,
        #[source]
        source: io::Error,
    },
    #[error("long-lived process {name:?} has no stdio pipes")]
    MissingPipes { name: String },
}

/// Backend shape: local argv execution, or an exec prefix into a sandbox.
#[derive(Clone)]
pub struct LongLivedProcessConfig {
    /// Approved run environment of the local backend; `child_env` overrides it.
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
    pub exec_prefix: Option<Vec<String>>,
    pub temp_dir: PathBuf,
    pub remote_execute: Option<Arc<RemoteExecute>>,
}

impl Default for LongLivedProcessConfig {
    fn default() -> Self {
        Self {
            env: Vec::new(),
            cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            exec_prefix: None,
            temp_dir: std::env::temp_dir(),
            remote_execute: None,
        }
    }
}

/// One environment's owned long-lived processes. The table and its lock are
/// one object: a concurrent first start can never see the table without the
/// lock, and attach/stop take that same lock.
pub struct LongLivedProcesses {
    table: Mutex<HashMap<String, Arc<Mutex<ManagedProcess>>>>,
    config: LongLivedProcessConfig,
    counter: AtomicU64,
}

impl LongLivedProcesses {
    pub fn new(config: LongLivedProcessConfig) -> Self {
        Self {
            table: Mutex::new(HashMap::new()),
            config,
            counter: AtomicU64::new(0),
        }
    }

    /// Mirror of upstream `_long_lived()` keys, for cleanup and introspection.
    pub fn tracked_names(&self) -> Vec<String> {
        self.table.lock().keys().cloned().collect()
    }

    fn remote_pidfile(&self) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let seq = self.counter.fetch_add(1, Ordering::Relaxed);
        let id = nanos
            ^ (u64::from(std::process::id()).wrapping_mul(0x9E37_79B9_7F4A_7C15))
            ^ seq.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        self.config
            .temp_dir
            .join(format!("hermes_llp_{id:016x}.pid"))
    }

    fn configure(&self, command: &mut Command, owns_group: bool) {
        command
            .current_dir(&self.config.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(unix)]
        {
            if owns_group {
                command.process_group(0);
            }
        }
    }

    fn spawn(
        &self,
        name: &str,
        argv: &[String],
        child_env: &[(String, String)],
    ) -> Result<Arc<Mutex<ManagedProcess>>, LongLivedProcessError> {
        if argv.is_empty() {
            return Err(LongLivedProcessError::EmptyArgv {
                name: name.to_string(),
            });
        }

        let (mut command, remote_pidfile, owns_group) = match &self.config.exec_prefix {
            None => {
                let mut env = self.config.env.clone();
                // Upstream local backend: _make_run_env({**self.env, **child_env}).
                env.extend(child_env.iter().cloned());
                let mut command = Command::new(&argv[0]);
                command.args(&argv[1..]).env_clear();
                for (key, value) in env {
                    command.env(key, value);
                }
                self.configure(&mut command, true);
                (command, None, true)
            }
            Some(prefix) => {
                let pidfile = self.remote_pidfile();
                let remote = remote_spawn_argv(prefix, &pidfile, argv, child_env);
                let mut command = Command::new(&remote[0]);
                command.args(&remote[1..]);
                // The local exec client inherits its backend's environment;
                // child_env is exported inside the sandbox by remote_argv.
                self.configure(&mut command, false);
                (command, Some(pidfile), false)
            }
        };

        let mut child = command
            .spawn()
            .map_err(|source| LongLivedProcessError::Spawn {
                name: name.to_string(),
                source,
            })?;
        let stdin = match child.stdin.take() {
            Some(pipe) => pipe,
            None => {
                let _ = child.kill();
                return Err(LongLivedProcessError::MissingPipes {
                    name: name.to_string(),
                });
            }
        };
        let stdout = match child.stdout.take() {
            Some(pipe) => pipe,
            None => {
                let _ = child.kill();
                return Err(LongLivedProcessError::MissingPipes {
                    name: name.to_string(),
                });
            }
        };
        let owned_pgid = if owns_group {
            group_of(&child)
        } else {
            None
        };

        Ok(Arc::new(Mutex::new(ManagedProcess {
            child,
            owned_pgid,
            remote_pidfile,
            stdin: SharedStdin::new(stdin),
            stdout: SharedStdout::new(stdout),
        })))
    }

    /// Start `argv` as `name`. A running name is refused; a stale record is
    /// reaped before the new process is handed out. A failed spawn keeps the
    /// stale record, whose children and pipes are still ours to stop.
    pub fn start_process(
        &self,
        name: &str,
        argv: &[String],
        child_env: Option<&[(String, String)]>,
    ) -> Result<ProcessStream, LongLivedProcessError> {
        let existing = self.table.lock().get(name).cloned();
        if let Some(handle) = existing {
            if handle.lock().is_running() {
                return Err(LongLivedProcessError::AlreadyRunning(name.to_string()));
            }
        }

        let mut table = self.table.lock();
        let stale = table.remove(name);
        let empty: [(String, String); 0] = [];
        let handle = match self.spawn(name, argv, child_env.unwrap_or(&empty)) {
            Ok(handle) => {
                table.insert(name.to_string(), handle.clone());
                handle
            }
            Err(err) => {
                if let Some(stale) = &stale {
                    table.insert(name.to_string(), stale.clone());
                }
                return Err(err);
            }
        };
        drop(table);

        if let Some(stale) = stale {
            self.reap(&stale);
        }
        Ok(self.stream(name, handle))
    }

    /// The running `name` this environment started, or `None`.
    pub fn attach_process(&self, name: &str) -> Option<ProcessStream> {
        let handle = self.table.lock().get(name).cloned()?;
        if !handle.lock().is_running() {
            return None;
        }
        Some(self.stream(name, handle))
    }

    /// Stop `name` (its whole group where the backend owns one); `false` if
    /// none was running. A leader that already exited still has its group swept.
    pub fn stop_process(&self, name: &str) -> bool {
        let handle = self.table.lock().remove(name);
        let Some(handle) = handle else {
            return false;
        };
        let was_running = handle.lock().is_running();
        self.reap(&handle);
        was_running
    }

    /// Stop and reap every process this environment started.
    pub fn stop_all_processes(&self) {
        let procs: Vec<_> = self.table.lock().drain().map(|(_, proc)| proc).collect();
        for proc in procs {
            self.reap(&proc);
        }
    }

    fn stream(&self, name: &str, handle: Arc<Mutex<ManagedProcess>>) -> ProcessStream {
        let (stdin, stdout) = {
            let proc = handle.lock();
            (proc.stdin.clone(), proc.stdout.clone())
        };
        ProcessStream {
            process_ref: ProcessRef {
                sandbox: String::new(),
                name: name.to_string(),
            },
            stdin,
            stdout,
            handle,
        }
    }

    /// Best-effort in-sandbox stop: kill the recorded service there, checking
    /// its start time so a recycled pid is never signalled.
    fn stop_remote_service(&self, handle: &Arc<Mutex<ManagedProcess>>) {
        let (pidfile, execute) = {
            let proc = handle.lock();
            (
                proc.remote_pidfile.clone(),
                self.config.remote_execute.clone(),
            )
        };
        if let (Some(pidfile), Some(execute)) = (pidfile, execute) {
            let command = remote_stop_command(&pidfile);
            if let Err(err) = execute(&command) {
                // Never silent: a service that survived its own stop is the next bug.
                log::warn!(
                    "long-lived service stop command failed for {}: {}",
                    pidfile.display(),
                    err
                );
            }
        }
    }

    /// Upstream `_reap_long_lived`: stop the sandbox service, kill the group,
    /// wait (escalating to SIGKILL), then close both pipes.
    fn reap(&self, handle: &Arc<Mutex<ManagedProcess>>) {
        self.stop_remote_service(handle);
        let mut proc = handle.lock();
        if proc.is_running() || proc.owned_pgid.is_some() {
            proc.kill();
        }
        if proc.wait_up_to(Duration::from_secs(5)).is_none() {
            let _ = proc.child.kill();
            let _ = proc.wait_up_to(Duration::from_secs(5));
        }
        proc.stdin.close();
        proc.stdout.close();
    }
}

impl Drop for LongLivedProcesses {
    fn drop(&mut self) {
        self.stop_all_processes();
    }
}

const SAFE_SHELL_BYTES: &[u8] = b"_@%+=:,./-";

/// POSIX sh quoting, matching `shlex.quote` for the words used here.
pub fn shell_quote(value: &str) -> String {
    if !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || SAFE_SHELL_BYTES.contains(&byte))
    {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

/// `prefix + ["bash", "-c", script]` exporting `env` and execing `argv`.
pub fn remote_argv(prefix: &[String], argv: &[String], env: &[(String, String)]) -> Vec<String> {
    let exports = env
        .iter()
        .map(|(key, value)| format!("export {key}={};", shell_quote(value)))
        .collect::<Vec<_>>()
        .join(" ");
    let words = argv
        .iter()
        .map(|word| shell_quote(word))
        .collect::<Vec<_>>()
        .join(" ");
    let script = format!("{exports} exec {words}");
    let mut remote = prefix.to_vec();
    remote.extend(["bash".to_string(), "-c".to_string(), script]);
    remote
}

const PID_RECORD: &str = r#"echo $$ $({ read -r s < /proc/$$/stat; } 2>/dev/null; s=${s##*\)}; set -- $s; echo "${20:-}") > @F@ 2>/dev/null"#;

/// The exec-prefix wrapper: POSIX sh by absolute path records its pid (and
/// /proc start time) inside the sandbox, then execs the service with argv as
/// positional words. `child_env` cannot hijack the wrapper's PATH/BASH_ENV.
pub fn remote_spawn_argv(
    prefix: &[String],
    pidfile: &Path,
    argv: &[String],
    child_env: &[(String, String)],
) -> Vec<String> {
    let record = PID_RECORD.replace("@F@", &shell_quote(&pidfile.to_string_lossy()));
    let wrapper = vec![
        "/bin/sh".to_string(),
        "-c".to_string(),
        format!("{record}; exec \"$@\""),
        "sh".to_string(),
    ];
    let mut words = wrapper;
    words.extend(argv.iter().cloned());
    remote_argv(prefix, &words, child_env)
}

const REMOTE_STOP: &str = r#"(set +e; f=@F@; p=; t=; { read -r p t < "$f"; } 2>/dev/null; case "$p" in ""|*[!0-9]*) p=;; esac; [ -n "$p" ] && [ "$p" -gt 1 ] 2>/dev/null || p=; if [ -n "$p" ] && [ -n "$t" ]; then c=$(cat /proc/"$p"/stat 2>/dev/null); c=${c##*\)}; set -- $c; [ "${20:-}" = "$t" ] || p=; fi; if [ -n "$p" ]; then pkill -TERM -P $p 2>/dev/null; kill -TERM $p 2>/dev/null; fi; rm -f "$f")"#;

/// The sandbox-side stop command. errexit is turned off first so no failed
/// probe can skip the pidfile's removal; only a decimal pid above 1 is
/// signalled, and only when its recorded start time still matches.
pub fn remote_stop_command(pidfile: &Path) -> String {
    REMOTE_STOP.replace("@F@", &shell_quote(&pidfile.to_string_lossy()))
}
