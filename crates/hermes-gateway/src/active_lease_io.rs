//! Deferred durable release of active-session leases.
//!
//! PARITY: `gateway/active_lease_io.py` @ a6d60ed (whole module). The local
//! visibility mask comes from `hermes_cli/active_sessions.py::mark_release_queued`
//! and `_without_queued_releases`, which upstream's `release_soon` calls.
//!
//! A turn end must not run the registry file rewrite on the event loop. This
//! module retires the lease from this process's registry view before queueing
//! the rewrite, so the next claim at `max_concurrent_sessions` (or a Desktop
//! writer taking over the same session) sees the slot free straight away.
//! Durable drops go to ONE worker, in turn-end order. The lease pins its
//! registry path at acquisition, so a release needs no profile scope.
//!
//! Divergence: upstream keeps a process-global pool and a module-global mask;
//! here the worker and mask are owned by `ActiveSessionRegistry`, so separate
//! registry homes have separate queues. Behavior at each seam is the same.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_CONCURRENT_SESSIONS: &str = "MAX_CONCURRENT_SESSIONS";
pub const SESSION_NOT_OWNED: &str = "SESSION_NOT_OWNED";
pub const SESSION_COORDINATION_UNAVAILABLE: &str = "SESSION_COORDINATION_UNAVAILABLE";

static TMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Machine-readable refusal plus its user-facing text.
#[derive(Debug)]
pub struct Refusal {
    pub reason: &'static str,
    pub message: String,
}

/// A queued durable drop. Test doubles block the single worker with one of
/// these, exactly as upstream's test passes a lease whose `release` stalls.
pub trait DurableRelease: Send + 'static {
    fn release(&self);
}

/// The single-worker release queue and the in-process visibility mask.
pub struct ReleaseQueue {
    tx: Sender<Box<dyn DurableRelease>>,
    queued: Arc<Mutex<HashSet<String>>>,
}

impl ReleaseQueue {
    fn start() -> Self {
        let (tx, rx) = mpsc::channel::<Box<dyn DurableRelease>>();
        thread::Builder::new()
            .name("active-lease-io".into())
            .spawn(move || {
                for job in rx {
                    job.release();
                }
            })
            .expect("spawn active-lease-io worker");
        Self {
            tx,
            queued: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    /// Queue a durable operation on the same worker as lease releases.
    pub fn submit(&self, job: Box<dyn DurableRelease>) {
        if self.tx.send(job).is_err() {
            log::debug!("Active lease release worker is gone");
        }
    }

    fn mark_queued(&self, lease_id: &str) {
        self.queued
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .insert(lease_id.to_owned());
    }

    fn unmark(&self, lease_id: &str) {
        self.queued
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .remove(lease_id);
    }

    fn is_queued(&self, lease_id: &str) -> bool {
        self.queued
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .contains(lease_id)
    }
}

/// A lease over one session in one registry file.
#[derive(Clone)]
pub struct ActiveLease {
    pub lease_id: String,
    pub session_id: String,
    pub surface: String,
    state_path: std::path::PathBuf,
    io_lock: Arc<Mutex<()>>,
    released: Arc<AtomicBool>,
    queue: Arc<ReleaseQueue>,
}

impl ActiveLease {
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn is_released(&self) -> bool {
        self.released.load(Ordering::SeqCst)
    }

    fn entry(&self) -> Value {
        let started_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64();
        json!({
            "lease_id": self.lease_id,
            "session_id": self.session_id,
            "surface": self.surface,
            "pid": std::process::id(),
            "started_at": started_at,
        })
    }

    /// Drop the lease from the durable registry. Idempotent, like upstream's
    /// `ActiveSessionLease.release()`. Durable I/O errors are debug-logged:
    /// neither the worker nor `release_soon` can fail a turn end.
    pub fn release(&self) {
        self.queue.unmark(&self.lease_id);
        if self.released.swap(true, Ordering::SeqCst) {
            return;
        }
        let _guard = self.io_lock.lock().unwrap_or_else(|err| err.into_inner());
        if let Err(err) = durable_drop(&self.state_path, &self.lease_id) {
            log::debug!("Failed to release active session slot: {err}");
        }
    }
}

impl DurableRelease for ActiveLease {
    fn release(&self) {
        ActiveLease::release(self);
    }
}

/// Retire `lease` from this process's view now; queue its durable drop.
///
/// PARITY: `release_soon` (upstream lines 25-35). The visibility mask is set
/// before submit, so a claim on the loop cannot see the old slot even when the
/// worker is still busy with an earlier release.
pub fn release_soon(lease: &ActiveLease) {
    if lease.is_released() {
        return;
    }
    lease.queue.mark_queued(&lease.lease_id);
    lease.queue.submit(Box::new(lease.clone()));
}

/// Active-session leases for one registry file.
pub struct ActiveSessionRegistry {
    state_path: std::path::PathBuf,
    max_concurrent_sessions: Option<usize>,
    io_lock: Arc<Mutex<()>>,
    queue: Arc<ReleaseQueue>,
}

impl ActiveSessionRegistry {
    pub fn new(home: &Path, max_concurrent_sessions: Option<usize>) -> Self {
        Self {
            state_path: home.join("runtime").join("active_sessions.json"),
            max_concurrent_sessions,
            io_lock: Arc::new(Mutex::new(())),
            queue: Arc::new(ReleaseQueue::start()),
        }
    }

    pub fn release_queue(&self) -> &ReleaseQueue {
        &self.queue
    }

    /// Claim a slot: `(lease, None)` or a typed refusal. Queued releases are
    /// hidden here first, so the cap and per-session ownership see the same
    /// registry view as a turn that ended inline.
    pub fn claim(&self, session_id: &str, surface: &str) -> Result<ActiveLease, Refusal> {
        let _guard = self.io_lock.lock().unwrap_or_else(|err| err.into_inner());
        let mut entries = self.visible_entries()?;
        if entries
            .iter()
            .any(|entry| entry.get("session_id").and_then(Value::as_str) == Some(session_id))
        {
            return Err(Refusal {
                reason: SESSION_NOT_OWNED,
                message: format!(
                    "This chat is open in another Hermes window/terminal: {session_id}"
                ),
            });
        }
        if let Some(cap) = self
            .max_concurrent_sessions
            .filter(|cap| entries.len() >= *cap)
        {
            return Err(Refusal {
                reason: MAX_CONCURRENT_SESSIONS,
                message: format!(
                    "Hermes is at the active session limit ({}/{cap}). Try again when another session finishes.",
                    entries.len()
                ),
            });
        }
        let lease = ActiveLease {
            lease_id: format!(
                "{}-{:016x}",
                std::process::id(),
                TMP_SEQUENCE.fetch_add(1, Ordering::SeqCst)
            ),
            session_id: session_id.to_owned(),
            surface: surface.to_owned(),
            state_path: self.state_path.clone(),
            io_lock: self.io_lock.clone(),
            released: Arc::new(AtomicBool::new(false)),
            queue: self.queue.clone(),
        };
        entries.push(lease.entry());
        write_entries(&self.state_path, &entries).map_err(|err| Refusal {
            reason: SESSION_COORDINATION_UNAVAILABLE,
            message: format!("Active-session registry is unavailable: {err}"),
        })?;
        Ok(lease)
    }

    fn visible_entries(&self) -> Result<Vec<Value>, Refusal> {
        let entries = read_entries(&self.state_path).map_err(|err| Refusal {
            reason: SESSION_COORDINATION_UNAVAILABLE,
            message: format!("Active-session registry is unavailable: {err}"),
        })?;
        Ok(entries
            .into_iter()
            .filter(|entry| {
                !self.is_queued(entry.get("lease_id").and_then(Value::as_str).unwrap_or(""))
            })
            .collect())
    }

    fn is_queued(&self, lease_id: &str) -> bool {
        self.queue.is_queued(lease_id)
    }
}

fn lease_id_of(entry: &Value) -> Option<&str> {
    entry.get("lease_id").and_then(Value::as_str)
}

fn read_entries(path: &Path) -> io::Result<Vec<Value>> {
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let doc: Value = serde_json::from_str(&raw)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    match doc.get("entries") {
        Some(Value::Array(entries)) if entries.iter().all(Value::is_object) => Ok(entries.clone()),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "active session registry has invalid shape",
        )),
    }
}

fn write_entries(path: &Path, entries: &[Value]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_file_name(format!(
        "{}.tmp.{}.{}",
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        std::process::id(),
        TMP_SEQUENCE.fetch_add(1, Ordering::SeqCst)
    ));
    let encoded = serde_json::to_vec(&json!({ "entries": entries }))
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    fs::write(&tmp, encoded)?;
    fs::rename(&tmp, path)
}

fn durable_drop(path: &Path, lease_id: &str) -> io::Result<()> {
    let entries = read_entries(path)?;
    let before = entries.len();
    let kept: Vec<Value> = entries
        .into_iter()
        .filter(|entry| lease_id_of(entry) != Some(lease_id))
        .collect();
    if kept.len() != before {
        write_entries(path, &kept)?;
    }
    Ok(())
}
