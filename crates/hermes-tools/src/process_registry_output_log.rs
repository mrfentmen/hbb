//! File-backed output for background processes a registered worker starts.
//!
//! PARITY: `terminal_backends/process_registry_output_log.py` @ a6d60ed (135
//! lines). A worker-owned pipe dies with the worker, so the child writes to a
//! profile-scoped log and its shell records the exit beside it; whichever
//! interpreter adopts the checkpoint entry next tails the same file.
//!
//! Divergences, each at a seam the Python module imports rather than defines:
//! - `is_worker_process()` comes from `agent.runtime_session_store`; the
//!   caller passes that verdict as `is_worker` to `worker_output_log`.
//! - `RESULT_RETENTION_SECONDS` from `process_registry_results` is copied here
//!   (7 days) because that module is a separate ledger row.
//! - `ProcessOutputLogMixin` becomes [`tail_output_log`] plus
//!   [`OutputLogReader`]: the host supplies `_clean_shell_noise`,
//!   `_ingest_output`, the poll/finish flags, and `_finish_*`. The decoder and
//!   drain rules are implemented here, not deferred to the host.
//! - `open_output_log` returns an owned `File` (closed on drop) instead of a
//!   raw fd the spawner must `os.close`.
//! - Directory/open failures are logged and the path is still returned; the
//!   Python module lets those exceptions escape to its caller.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

/// Upstream `process_registry_results.RESULT_RETENTION_SECONDS`.
pub const RESULT_RETENTION_SECONDS: u64 = 7 * 24 * 60 * 60;
/// Upstream `_TAIL_SECONDS`.
pub const TAIL_SECONDS: Duration = Duration::from_millis(200);
/// Upstream `_FINAL_DRAIN_MAX_BYTES`: stop draining an orphan's late writes.
pub const FINAL_DRAIN_MAX_BYTES: usize = 1 << 20;

const READ_CHUNK_BYTES: usize = 65_536;
const LOG_SUFFIX: &str = ".log";

/// Upstream `output_dir`: `get_hermes_home()/logs/process-output`.
pub fn output_dir() -> PathBuf {
    hermes_constants::get_hermes_home()
        .join("logs")
        .join("process-output")
}

/// Upstream `worker_output_log`: `None` outside a registered worker; inside
/// one, keep the owner-only directory and retire only logs with a recorded
/// exit older than the retention window (a quiet process may run longer).
pub fn worker_output_log(session_id: &str, is_worker: bool) -> Option<PathBuf> {
    if !is_worker {
        return None;
    }
    let directory = output_dir();
    match fs::create_dir_all(&directory) {
        Ok(()) => {
            #[cfg(unix)]
            if let Err(err) = fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)) {
                log::warn!(
                    "Process output dir {} not owner-only: {}",
                    directory.display(),
                    err
                );
            }
        }
        Err(err) => {
            log::warn!(
                "Process output dir {} unavailable: {}",
                directory.display(),
                err
            );
        }
    }
    prune_exited_logs(&directory);
    Some(directory.join(format!("{session_id}{LOG_SUFFIX}")))
}

fn prune_exited_logs(directory: &Path) {
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(RESULT_RETENTION_SECONDS))
        .unwrap_or(UNIX_EPOCH);
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("proc_") || !name.ends_with(".exit") {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .unwrap_or(UNIX_EPOCH);
        if modified >= cutoff {
            continue;
        }
        let path = entry.path();
        // A quiet process has no exit file; a recorded exit is the only
        // proof its log can be retired. Missing siblings are fine.
        let _ = fs::remove_file(path.with_extension("log"));
        let _ = fs::remove_file(path);
    }
}

/// Upstream `adoptable_log`: a checkpointed log path, only when it names this
/// profile's output directory. `""` is the upstream rejection value.
pub fn adoptable_log(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let log = Path::new(path);
    let directory = output_dir();
    let has_log_suffix = log
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with(LOG_SUFFIX) && name != LOG_SUFFIX);
    if log.parent() == Some(directory.as_path()) && has_log_suffix {
        path.to_string()
    } else {
        String::new()
    }
}

/// Upstream `open_output_log`: owner-only append descriptor for the child's
/// stdout+stderr (the parent drops this handle after spawn).
pub fn open_output_log(log: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).append(true);
    #[cfg(unix)]
    options.mode(0o600);
    options.open(log)
}

/// Upstream `_exit_path`: the sibling file the shell writes its status to.
pub fn exit_path(log: &Path) -> PathBuf {
    log.with_extension("exit")
}

/// Upstream `shlex.quote`: leave shell-safe bytes bare, single-quote the rest.
fn shell_quote(value: &str) -> String {
    if value.is_empty() {
        return "''".to_string();
    }
    if value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&byte))
    {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

/// Upstream `record_exit_command`: prefix the command so an interpreter that
/// adopts the process after the spawner exited still gets its exit status.
pub fn record_exit_command(log: &Path, command: &str) -> String {
    let target = shell_quote(&exit_path(log).to_string_lossy());
    format!(
        "__hermes_exit_file={target}; trap 'printf \"%s\\n\" \"$?\" > \
         \"$__hermes_exit_file\"' EXIT\n{command}"
    )
}

/// Upstream `recorded_exit_code`: the shell's status, or `None` when the file
/// is missing, unreadable, or not an integer. A UTF-8 BOM is tolerated.
pub fn recorded_exit_code(log: &Path) -> Option<i32> {
    let raw = fs::read(exit_path(log)).ok()?;
    let raw = raw.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&raw);
    std::str::from_utf8(raw).ok()?.trim().parse::<i32>().ok()
}

/// Upstream `_finish_exited` reason for a spawner that vanished without a
/// recorded status (SIGKILL, or an exec past the shell trap).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinishReason {
    Exited,
    Lost,
}

/// The registry methods `ProcessOutputLogMixin` calls. Upstream supplies them
/// on the subclass; here the adopting registry implements this trait.
pub trait OutputLogReader {
    /// `_clean_shell_noise`: strip shell startup warnings from the head.
    fn clean_shell_noise(&self, text: &str) -> String;
    /// `_ingest_output`: buffer, watch, and stream one decoded chunk.
    fn ingest_output(&self, text: &str);
    /// `_reader_finish_requested.is_set()`: poll/kill asked this reader to stop.
    fn finish_requested(&self) -> bool;
    /// `proc.poll() is None`, or `_detached_host_fate(...) == "running"`.
    fn process_running(&self) -> bool;
    /// Whether the spawner still holds a `Popen` (no adopter).
    fn has_process_handle(&self) -> bool;
    /// `_finish_reader(..., "Log", proc.wait, ...)`: the decoder tail was
    /// already ingested; the host now reaps the child and records its status.
    fn finish_with_process(&self);
    /// `_finish_exited(session, code, reason, source)`.
    fn finish_exited(&self, exit_code: i32, reason: FinishReason, source: &'static str);
}

/// Streaming UTF-8 decoder with Python's `errors="replace"` behavior: hold an
/// incomplete sequence until the next chunk, emit U+FFFD for invalid bytes.
struct IncrementalUtf8 {
    pending: Vec<u8>,
}

impl IncrementalUtf8 {
    fn new() -> Self {
        Self {
            pending: Vec::new(),
        }
    }

    fn decode(&mut self, chunk: &[u8]) -> String {
        self.pending.extend_from_slice(chunk);
        let mut out = String::new();
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(text) => {
                    out.push_str(text);
                    self.pending.clear();
                    return out;
                }
                Err(err) => {
                    let valid = err.valid_up_to();
                    // `valid_up_to` is a UTF-8 boundary by contract.
                    out.push_str(std::str::from_utf8(&self.pending[..valid]).unwrap_or(""));
                    match err.error_len() {
                        // Incomplete at the end of the chunk: buffer it.
                        None => {
                            self.pending.drain(..valid);
                            return out;
                        }
                        Some(len) => {
                            self.pending.drain(..valid + len);
                            out.push('\u{FFFD}');
                        }
                    }
                }
            }
        }
    }

    fn finish(self) -> String {
        if self.pending.is_empty() {
            String::new()
        } else {
            String::from_utf8_lossy(&self.pending).into_owned()
        }
    }
}

struct HeadNoise<'a> {
    reader: &'a dyn OutputLogReader,
    head_noise: bool,
}

impl HeadNoise<'_> {
    fn ingest(&mut self, text: &str) {
        let mut text = text.to_string();
        if self.head_noise {
            text = self.reader.clean_shell_noise(&text);
            self.head_noise = text.trim().is_empty();
        }
        self.reader.ingest_output(&text);
    }
}

/// Upstream `ProcessOutputLogMixin._log_reader_loop`: tail `log` until the
/// process ends, then finish. Liveness is decided before each read: once the
/// process is gone, every byte it wrote is readable. After the process ends an
/// orphaned grandchild may keep appending, so draining is capped.
pub fn tail_output_log(log: &Path, reader: &dyn OutputLogReader) {
    let mut decoder = IncrementalUtf8::new();
    let mut ingest = HeadNoise {
        reader,
        head_noise: true,
    };
    let mut stream = match File::open(log) {
        Ok(stream) => stream,
        Err(err) => {
            log::warn!("Process output log {} unreadable: {}", log.display(), err);
            finish_tail(log, reader, decoder, &mut ingest);
            return;
        }
    };
    let mut buffer = [0u8; READ_CHUNK_BYTES];
    let mut drained = 0usize;
    loop {
        // Decided BEFORE the read: a chunk read after the process died belongs
        // to it, not to a later orphan still holding the descriptor.
        let alive = !reader.finish_requested() && reader.process_running();
        let read = match stream.read(&mut buffer) {
            Ok(read) => read,
            Err(err) => {
                log::warn!("Process output log {} unreadable: {}", log.display(), err);
                break;
            }
        };
        if read > 0 {
            let text = decoder.decode(&buffer[..read]);
            if !text.is_empty() {
                ingest.ingest(&text);
            }
            if !alive {
                drained += read;
            }
            if drained < FINAL_DRAIN_MAX_BYTES {
                continue;
            }
        }
        if !alive {
            break;
        }
        std::thread::sleep(TAIL_SECONDS);
    }
    finish_tail(log, reader, decoder, &mut ingest);
}

fn finish_tail(
    log: &Path,
    reader: &dyn OutputLogReader,
    decoder: IncrementalUtf8,
    ingest: &mut HeadNoise<'_>,
) {
    let tail = decoder.finish();
    if !tail.is_empty() {
        ingest.ingest(&tail);
    }
    if reader.has_process_handle() {
        reader.finish_with_process();
        return;
    }
    match recorded_exit_code(log) {
        Some(code) => reader.finish_exited(code, FinishReason::Exited, ""),
        None => reader.finish_exited(-1, FinishReason::Lost, "backend_lost"),
    }
}
