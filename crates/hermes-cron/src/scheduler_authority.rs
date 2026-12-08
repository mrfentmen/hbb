//! Transport-only cron execution; output and delivery stay with the firing scheduler.
//!
//! PARITY: `cron/scheduler_authority.py` @ a6d60ed. Upstream behavior tests:
//! `tests/cron/test_canonical_cron.py`, `tests/cron/test_canonical_receipt_bookkeeping.py`,
//! `tests/cron/test_cron_recover_pause.py`, `tests/cron/test_cron_refusal_text.py`,
//! `tests/cron/test_canonical_completion_retention.py`, `tests/cron/test_tick_without_gateway.py`.
//!
//! Upstream is async and dispatches through the gateway owner or a remote RPC. This module
//! keeps the authority decisions and the durable admission journal, and takes the owner
//! call, cancel signal, backoff clock and progress touch as explicit seams. The caller
//! resolves the profile home, binds the owner scope and performs the loop hop; no gateway,
//! store or scheduler API is guessed here. Delivery and terminal bookkeeping are likewise
//! caller seams: only the result verdict and pause identity are decided here.
//!
//! Divergences (RULES §2):
//! - `journal_path` takes the home path instead of reading `get_hermes_home()`.
//! - The owner-loop check is an injected flag; Rust has no asyncio loop to detect.
//! - `cron_failure_marker_error` implements Python `splitlines` for LF/CRLF/CR, the line
//!   breaks present in the upstream pin (`scheduler_turn_verdict.py`).

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use thiserror::Error;

/// The agent can declare a failed turn with this exact standalone first line.
pub const CRON_FAILURE_MARKER: &str = "[CRON_FAILURE]";
/// A "successful" turn with a blank answer is a soft failure.
pub const EMPTY_RESPONSE_ERROR: &str =
    "Agent completed but produced empty response (model error, timeout, or misconfiguration)";
/// Only an unknown receipt pauses; a definite refusal or missing admission is a failed run.
pub const UNKNOWN_REASON: &str = "Canonical cron unknown; no automatic re-execution";
pub const MISSING_ADMISSION_ERROR: &str =
    "Cron admission missing: the owner never admitted this fire";
/// `cron/executions.py:43` — a dead firer already booked these states; never replay them.
pub const FIRER_FINISHED_STATES: [&str; 3] = ["completed", "failed", "cancelled"];

/// The upstream `CronExecutionUnknown`: the owner may have accepted the fire, so never book
/// it as failed or re-fire it.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CronExecutionUnknown {
    #[error("cron admission identity conflict")]
    IdentityConflict,
    #[error("cron synchronous execution must run off the owner event loop")]
    OwnerLoop,
    #[error("unknown_execution: cron admission was not replayed")]
    UnknownExecution,
    #[error("Cron execution unverified; reconcile {journal}: {cause}")]
    Unverified {
        journal: PathBuf,
        cause: String,
    },
}

/// An RPC exception. The type name is the upstream `error_type_name(exc)`; only a gateway
/// transport failure proves nothing about admission on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcFailure {
    pub error_type: String,
    pub message: String,
    pub gateway: bool,
}

impl RpcFailure {
    pub fn gateway(error_type: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            error_type: error_type.into(),
            message: message.into(),
            gateway: true,
        }
    }

    pub fn owner(error_type: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            error_type: error_type.into(),
            message: message.into(),
            gateway: false,
        }
    }
}

impl fmt::Display for RpcFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.error_type, self.message)
    }
}

/// `resume_job` refuses a one-shot whose instant has passed; the pause stays for the operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeError {
    ValueError,
}

/// The four-element cron result: `(success, document, answer, error)`.
pub type RunResult = [Value; 4];

/// The exact failure a pre-admission refusal or a missing admission books.
pub fn failure_result(job_id: &str, error: impl Into<String>) -> RunResult {
    let error = error.into();
    [
        Value::Bool(false),
        Value::String(format!("# Cron Job: {job_id} (FAILED)\n\n{error}\n")),
        Value::String(String::new()),
        Value::String(error),
    ]
}

/// Python truthiness of a parsed JSON value (upstream `if paused`, `not record.get(...)`).
fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_none_or(|n| n != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// Python `str.splitlines` for the line breaks the cron verdict can contain.
fn py_splitlines(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\n' || bytes[i] == b'\r' {
            lines.push(&text[start..i]);
            if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 1;
            }
            start = i + 1;
        }
        i += 1;
    }
    if start < bytes.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// Python `json.dumps` string escaping with the default `ensure_ascii=True` and quotes.
fn py_json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c as u32 >= 0x10000 => {
                let v = c as u32 - 0x10000;
                out.push_str(&format!(
                    "\\u{:04x}\\u{:04x}",
                    0xd800 + (v >> 10),
                    0xdc00 + (v & 0x3ff)
                ));
            }
            c if c as u32 > 0x7f || c as u32 < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// SHA-256 of `json.dumps([job_id, request_id]).encode()` — the admission journal identity.
/// Hand-rolled so no dependency or `Cargo.lock` change is needed for this port.
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h = [
        0x6a09e667_u32, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bits = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0_u32; 64];
        for (i, word) in w.iter_mut().enumerate().take(16) {
            *word = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d) = (h[0], h[1], h[2], h[3]);
        let (mut e, mut f, mut g, mut hh) = (h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{word:08x}"));
    }
    out
}

/// `<home>/cron/admissions/<sha256(json.dumps([job_id, request_id]))>.json`.
pub fn journal_path(home: &Path, job_id: &str, request_id: &str) -> PathBuf {
    let key = format!("[{}, {}]", py_json_string(job_id), py_json_string(request_id));
    home.join("cron")
        .join("admissions")
        .join(format!("{}.json", sha256_hex(key.as_bytes())))
}

/// The identity of a fire, persisted in every admission journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdmissionParams {
    pub job_id: String,
    pub request_id: String,
    pub extra_prompt: Option<String>,
}

/// The exact pause this recovery uncertainty caused, so only that pause is ever lifted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PauseIdentity {
    #[serde(default)]
    pub paused_at: Value,
    #[serde(default)]
    pub reason: Value,
}

/// `{'paused_at': ..., 'reason': ...}` for a real pause; `true` for a falsy one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PauseRecord {
    Flag(bool),
    Identity(PauseIdentity),
}

/// `_pause_identity` — `paused_reason` upstream, `reason` on the journal.
pub fn pause_identity(paused: Option<&Map<String, Value>>) -> PauseRecord {
    match paused.filter(|p| !p.is_empty()) {
        Some(p) => PauseRecord::Identity(PauseIdentity {
            paused_at: p.get("paused_at").cloned().unwrap_or(Value::Null),
            reason: p.get("paused_reason").cloned().unwrap_or(Value::Null),
        }),
        None => PauseRecord::Flag(true),
    }
}

/// True only when the job is still paused by exactly the recorded pause.
pub fn should_lift_pause(pause: &PauseRecord, job: Option<&Map<String, Value>>) -> bool {
    let PauseRecord::Identity(identity) = pause else {
        return false;
    };
    let null = Value::Null;
    job.is_some_and(|job| {
        job.get("state").and_then(Value::as_str) == Some("paused")
            && job.get("paused_at").unwrap_or(&null) == &identity.paused_at
            && job.get("paused_reason").unwrap_or(&null) == &identity.reason
    })
}

fn read_record(path: &Path) -> io::Result<Value> {
    let bytes = fs::read(path)?;
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    let text = std::str::from_utf8(bytes)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    serde_json::from_str(text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

static WRITE_SEQ: AtomicU64 = AtomicU64::new(0);

/// `atomic_json_write(..., mode=0o600, fsync_dir=True)`: fsynced file, 0600, rename, fsynced dir.
fn write_record(path: &Path, record: &Value) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "journal has no file name"))?
        .to_string_lossy();
    let tmp = path.with_file_name(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        WRITE_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let write = || -> io::Result<()> {
        {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)?;
            let data = serde_json::to_vec(record)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            file.write_all(&data)?;
            file.sync_all()?;
        }
        #[cfg(unix)]
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
        fs::rename(&tmp, path)?;
        if let Some(parent) = path.parent() {
            File::open(parent)?.sync_all()?;
        }
        Ok(())
    };
    match write() {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// The recorded completion ids whose admission journal still exists. An id without one is
/// a dead tombstone: only journal recovery can replay it into `mark_job_run`.
pub fn replayable_completions<'a>(
    home: &Path,
    job_id: &str,
    completions: impl IntoIterator<Item = &'a str>,
) -> Vec<String> {
    completions
        .into_iter()
        .filter(|eid| journal_path(home, job_id, eid).exists())
        .map(str::to_owned)
        .collect()
}

pub struct PauseDeps<'a> {
    pub pause_job: &'a mut dyn FnMut(&str, &str) -> Option<Map<String, Value>>,
}

/// The firer pauses for an unverified admission and records that exact pause on its journal.
pub fn pause_for_unknown(
    home: &Path,
    job_id: &str,
    execution_id: &str,
    reason: &str,
    deps: &mut PauseDeps<'_>,
) -> io::Result<()> {
    let paused = (deps.pause_job)(job_id, reason);
    let journal = journal_path(home, job_id, execution_id);
    if paused.as_ref().is_some_and(|p| !p.is_empty()) && journal.exists() {
        let mut record = read_record(&journal)?;
        record["pause_recorded"] = serde_json::to_value(pause_identity(paused.as_ref()))
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        write_record(&journal, &record)?;
    }
    Ok(())
}

pub struct LiftDeps<'a> {
    pub get_job: &'a dyn Fn(&str) -> Option<Map<String, Value>>,
    pub resume_job: &'a mut dyn FnMut(&str) -> Result<(), ResumeError>,
}

/// A verified terminal receipt lifts only the pause it caused; a one-shot stays paused.
pub fn lift_pause(job_id: &str, pause: &PauseRecord, deps: &mut LiftDeps<'_>) -> bool {
    if !should_lift_pause(pause, (deps.get_job)(job_id).as_ref()) {
        return false;
    }
    (deps.resume_job)(job_id).is_ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Submit,
    Recover,
    Status,
    Cancel,
}

impl Op {
    pub fn method(self) -> &'static str {
        match self {
            Op::Submit => "submit",
            Op::Recover => "recover",
            Op::Status => "status",
            Op::Cancel => "cancel",
        }
    }
}

pub struct RunContext<'a> {
    pub home: &'a Path,
    /// `owner_for_home(home)` found an in-process authority.
    pub owner_present: bool,
    /// The caller is already on the owner's event loop.
    pub on_owner_loop: bool,
    pub execution_id: Option<String>,
    pub extra_prompt: Option<String>,
}

pub struct RunDeps<'a> {
    pub call: &'a mut dyn FnMut(Op, &Value) -> Result<Value, RpcFailure>,
    pub cancel: &'a dyn Fn() -> bool,
    pub sleep: &'a dyn Fn(Duration),
    pub touch_progress: &'a mut dyn FnMut(&str),
    pub new_id: &'a dyn Fn() -> String,
}

struct RunFault {
    attempted: bool,
    error_type: String,
    message: String,
}

fn fault(error_type: impl Into<String>, message: impl Into<String>, attempted: bool) -> RunFault {
    RunFault {
        attempted,
        error_type: error_type.into(),
        message: message.into(),
    }
}

type RunOutcome = Result<RunResult, (PathBuf, RunFault)>;

fn run_inner(
    job: &mut Map<String, Value>,
    ctx: &RunContext<'_>,
    deps: &mut RunDeps<'_>,
) -> RunOutcome {
    let mut request_id = ctx
        .execution_id
        .clone()
        .filter(|id| !id.is_empty())
        .or_else(|| {
            job.get("execution_id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
        });
    if request_id.is_none() {
        let generated = (deps.new_id)();
        job.insert("execution_id".to_owned(), Value::String(generated.clone()));
        request_id = Some(generated);
    }
    let request_id = request_id.expect("request id resolved");
    let job_id = job
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            (
                PathBuf::new(),
                fault("KeyError", "'id'", false),
            )
        })?
        .to_owned();
    let params = json!({
        "job_id": job_id,
        "request_id": request_id,
        "extra_prompt": ctx.extra_prompt,
    });
    let journal = journal_path(ctx.home, &job_id, &request_id);
    let mut record = if journal.exists() {
        let saved = read_record(&journal)
            .map_err(|e| (journal.clone(), fault("OSError", e.to_string(), false)))?;
        if saved.get("params") != Some(&params) {
            return Err((
                journal,
                fault("CronExecutionUnknown", "cron admission identity conflict", false),
            ));
        }
        saved
    } else {
        json!({ "params": params, "receipt": null })
    };

    if ctx.owner_present && ctx.on_owner_loop {
        return Err((
            journal,
            fault(
                "RuntimeError",
                "cron synchronous execution must run off the owner event loop",
                false,
            ),
        ));
    }

    // The durable journal is written before submit, so every failure from here on is unverified.
    let save = |record: &Value, path: &Path| -> Result<(), (PathBuf, RunFault)> {
        write_record(path, record)
            .map_err(|e| (path.to_path_buf(), fault("OSError", e.to_string(), true)))
    };
    save(&record, &journal)?;

    let receipt = match (deps.call)(Op::Submit, &params) {
        Ok(receipt) => receipt,
        Err(err) => {
            if !ctx.owner_present && !err.gateway {
                return Err((journal, fault(err.error_type, err.message, true)));
            }
            let state = (deps.call)(Op::Recover, &params)
                .map_err(|e| (journal.clone(), fault(e.error_type, e.message, true)))?;
            match state.get("status").and_then(Value::as_str).unwrap_or("") {
                "missing" => {
                    let result = failure_result(&job_id, err.to_string());
                    record["refusal"] = serde_json::to_value(&result)
                        .map_err(|e| (journal.clone(), fault("TypeError", e.to_string(), true)))?;
                    record["job"] = serde_json::to_value(&*job)
                        .map_err(|e| (journal.clone(), fault("TypeError", e.to_string(), true)))?;
                    save(&record, &journal)?;
                    return Ok(result);
                }
                "queued" | "started" | "terminal" => json!({
                    "session_id": state.get("session_id").cloned().unwrap_or(Value::Null),
                    "admission_id": state.get("admission_id").cloned().unwrap_or(Value::Null),
                }),
                _ => return Err((journal, fault(err.error_type, err.message, true))),
            }
        }
    };
    record["receipt"] = receipt.clone();
    save(&record, &journal)?;

    let mut delay_ms = 100_u64;
    let mut progress: Option<Value> = None;
    loop {
        if (deps.cancel)() {
            (deps.call)(Op::Cancel, &receipt)
                .map_err(|e| (journal.clone(), fault(e.error_type, e.message, true)))?;
        }
        let state = (deps.call)(Op::Status, &receipt)
            .map_err(|e| (journal.clone(), fault(e.error_type, e.message, true)))?;
        let stamp = state.get("progress_at").cloned().filter(|v| !v.is_null());
        if stamp.is_some() && stamp != progress {
            progress = stamp;
            (deps.touch_progress)(&request_id);
        }
        match state.get("status").and_then(Value::as_str).unwrap_or("") {
            "terminal" => {
                if let Some(flags) = state.get("job_flags").and_then(Value::as_object) {
                    for (key, value) in flags {
                        job.insert(key.clone(), value.clone());
                    }
                }
                let result: RunResult = serde_json::from_value(
                    state.get("result").cloned().unwrap_or(Value::Null),
                )
                .map_err(|e| (journal.clone(), fault("ValueError", e.to_string(), true)))?;
                return Ok(result);
            }
            "unknown" => {
                return Err((
                    journal,
                    fault(
                        "CronExecutionUnknown",
                        "unknown_execution: cron admission was not replayed",
                        true,
                    ),
                ));
            }
            _ => {
                (deps.sleep)(Duration::from_millis(delay_ms));
                delay_ms = (delay_ms * 2).min(2000);
            }
        }
    }
}

/// Write the journal, submit through the owner or gateway, and observe to a terminal receipt.
/// Any failure after the journal is durable becomes `CronExecutionUnknown`; a definite
/// refusal before admission is booked as an ordinary failed run.
pub fn run_canonical_job(
    job: &mut Map<String, Value>,
    ctx: &RunContext<'_>,
    deps: &mut RunDeps<'_>,
) -> Result<RunResult, CronExecutionUnknown> {
    match run_inner(job, ctx, deps) {
        Ok(result) => Ok(result),
        Err((journal, f)) if f.attempted => Err(CronExecutionUnknown::Unverified {
            journal,
            cause: format!("{}: {}", f.error_type, f.message),
        }),
        Err((_, f)) => Ok(failure_result(
            job.get("id").and_then(Value::as_str).unwrap_or(""),
            format!("{}: {}", f.error_type, f.message),
        )),
    }
}

/// Only the exact, standalone first line declares failure; keep the rest as evidence.
pub fn cron_failure_marker_error(text: &str) -> Option<String> {
    let lines = py_splitlines(text);
    let first = lines.first()?;
    if first.trim_end() != CRON_FAILURE_MARKER {
        return None;
    }
    let evidence = lines[1..].join("\n").trim().to_owned();
    Some(if evidence.is_empty() {
        "Cron agent reported failure.".to_owned()
    } else {
        evidence
    })
}

/// `_apply_agent_failure_marker`: an agent-declared failure overrides its own success verdict.
pub fn apply_agent_failure_marker(
    job: &Map<String, Value>,
    success: bool,
    error: Option<String>,
    answer: &str,
) -> (bool, Option<String>, bool) {
    let marker = if success && !job.get("no_agent").is_some_and(py_truthy) {
        cron_failure_marker_error(answer)
    } else {
        None
    };
    if let Some(marker) = marker {
        return (false, Some(marker), true);
    }
    (success, error, false)
}

pub struct ReconcileDeps<'a> {
    pub owner_present: bool,
    pub allow_connect: bool,
    pub execution_owner_live: &'a dyn Fn(&str, &str) -> bool,
    pub get_execution: &'a dyn Fn(&str) -> Option<Map<String, Value>>,
    pub get_job: &'a dyn Fn(&str) -> Option<Map<String, Value>>,
    pub pause_job: &'a mut dyn FnMut(&str, &str) -> Option<Map<String, Value>>,
    pub resume_job: &'a mut dyn FnMut(&str) -> Result<(), ResumeError>,
    pub recover: &'a mut dyn FnMut(&AdmissionParams) -> Result<Value, RpcFailure>,
    /// Delivery, fire fence, empty-response failure and `finish_completed_run` live with the
    /// scheduler; returning true means the terminal outcome was booked and the pause can lift.
    pub finish: &'a mut dyn FnMut(&str, &RunResult, &Map<String, Value>) -> bool,
    pub warn: &'a mut dyn FnMut(&Path, &str),
}

fn reconcile_one(
    home: &Path,
    journal: &Path,
    deps: &mut ReconcileDeps<'_>,
) -> Result<(), String> {
    let mut record = read_record(journal).map_err(|e| e.to_string())?;
    let params: AdmissionParams = serde_json::from_value(
        record
            .get("params")
            .cloned()
            .ok_or_else(|| "cron journal has no params".to_owned())?,
    )
    .map_err(|e| e.to_string())?;
    if journal_path(home, &params.job_id, &params.request_id) != journal {
        return Err("cron journal identity conflict".to_owned());
    }
    if (deps.execution_owner_live)(&params.request_id, &params.job_id) {
        return Ok(());
    }
    if let Some(row) = (deps.get_execution)(&params.request_id)
        && row.get("job_id").and_then(Value::as_str) == Some(params.job_id.as_str())
        && row
            .get("status")
            .and_then(Value::as_str)
            .is_some_and(|s| FIRER_FINISHED_STATES.contains(&s))
    {
        fs::remove_file(journal).map_err(|e| e.to_string())?;
        return Ok(());
    }

    let mut state = if record.get("refusal").is_some() {
        json!({
            "status": "terminal",
            "result": record["refusal"].clone(),
            "job": record.get("job").cloned().unwrap_or(Value::Null),
        })
    } else {
        if !deps.owner_present && !deps.allow_connect {
            return Ok(());
        }
        (deps.recover)(&params).map_err(|e| e.to_string())?
    };

    if state.get("status").and_then(Value::as_str) == Some("missing") {
        let Some(current) = (deps.get_job)(&params.job_id) else {
            fs::remove_file(journal).map_err(|e| e.to_string())?;
            return Ok(());
        };
        state = json!({
            "status": "terminal",
            "job": current,
            "result": failure_result(&params.job_id, MISSING_ADMISSION_ERROR),
        });
    }
    if state.get("status").and_then(Value::as_str) == Some("unknown")
        && !record.get("pause_recorded").is_some_and(py_truthy)
    {
        let paused = (deps.pause_job)(&params.job_id, UNKNOWN_REASON);
        record["pause_recorded"] = serde_json::to_value(pause_identity(paused.as_ref()))
            .map_err(|e| e.to_string())?;
        write_record(journal, &record).map_err(|e| e.to_string())?;
    }
    if state.get("status").and_then(Value::as_str) != Some("terminal") {
        return Ok(());
    }

    let mut result: RunResult = serde_json::from_value(
        state
            .get("result")
            .cloned()
            .ok_or_else(|| "terminal receipt has no result".to_owned())?,
    )
    .map_err(|e| e.to_string())?;
    let mut job = state
        .get("job")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| "terminal receipt has no job".to_owned())?;
    if let Some(flags) = state.get("job_flags").and_then(Value::as_object) {
        for (key, value) in flags {
            job.insert(key.clone(), value.clone());
        }
    }
    job.insert(
        "execution_id".to_owned(),
        Value::String(params.request_id.clone()),
    );
    let success = result[0].as_bool().unwrap_or(false);
    let error = result[3].as_str().map(str::to_owned);
    let answer = result[2].as_str().unwrap_or("");
    let (success, error, _) = apply_agent_failure_marker(&job, success, error, answer);
    let (success, error) = if success && answer.trim().is_empty() {
        (false, Some(EMPTY_RESPONSE_ERROR.to_owned()))
    } else {
        (success, error)
    };
    result[0] = Value::Bool(success);
    result[3] = error.map_or(Value::Null, Value::String);
    if (deps.finish)(&params.request_id, &result, &job) {
        let pause = record
            .get("pause_recorded")
            .and_then(|p| serde_json::from_value::<PauseRecord>(p.clone()).ok())
            .unwrap_or(PauseRecord::Flag(true));
        lift_pause(
            &params.job_id,
            &pause,
            &mut LiftDeps {
                get_job: deps.get_job,
                resume_job: &mut *deps.resume_job,
            },
        );
    }
    Ok(())
}

/// Observe prepared fires; never submit missing or interrupted work. With
/// `allow_connect=false`, a headless tick leaves durable receipts for the next live owner.
pub fn reconcile_pending(home: &Path, deps: &mut ReconcileDeps<'_>) {
    let root = home.join("cron").join("admissions");
    let Ok(entries) = fs::read_dir(&root) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for journal in paths {
        if journal.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Err(message) = reconcile_one(home, &journal, deps) {
            (deps.warn)(&journal, &message);
        }
    }
}
