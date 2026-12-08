//! Durable Bot Chat live-delivery receipts (mailbox, not an execution queue).
//!
//! PARITY: `bots/live_delivery.py` @ a6d60ed (415 lines), reached through the
//! `tools/bot_live_delivery.py` shim ("moved to `bots.live_delivery`").
//!
//! The mailbox stores receipts; only the profile authority admits execution
//! (`gateway/session_bot.py`). This module ports the local, transport-free
//! surface: delivery-id validation, owner-pin validation, mailbox layout and
//! hardening, exact-id receipt reads/writes (BOM-tolerant), ticket-shape
//! checks, the cancel fence, and the canonical-to-queued publication mapping
//! the waiters poll. The authority RPC (`bot_relay.deliver` / `bot_relay.settle`
//! over the gateway websocket), `find_canonical_live_owner` (gateway
//! discovery + state-db tip), and `owner_holds_delivery` live in the gateway
//! crate, which owns the transport.
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - `_door` mints `uuid.uuid4().hex` when no id is given; here the id is a
//!   required caller input validated by [`validate_delivery_id`] (no rand/uuid
//!   dependency in this crate). Callers that need a fresh id generate 32-64
//!   lowercase hex bytes at their own seam.
//! - `_locked` uses `hermes_cli.active_sessions._FileLock`; here the mailbox
//!   `.lock` file is held with `flock(LOCK_EX)` directly (same mutual
//!   exclusion, released on drop). Readers via [`read_delivery_result`] and
//!   writers via [`cancel_queued_delivery`] join that lock, so a local
//!   poller never opens a partially rewritten receipt.
//! - `_write` uses `utils.atomic_json_write(indent=None, sort_keys=True)`;
//!   here receipts are written with sorted keys (serde_json `Map` ordering),
//!   `0o600`, and a directory fsync via `hermes-utils`. Whitespace layout is
//!   not byte-identical; parsed receipts compare equal and carry no BOM.
//! - `cancel_queued_delivery` stamps `completed_at` from the system clock
//!   (`time.time_ns()` upstream) instead of taking it as a parameter.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

/// Upstream `DELIVERY_DIR_NAME`.
pub const DELIVERY_DIR_NAME: &str = "bot_live_delivery";
/// Upstream `_POLL_SECONDS`.
pub const POLL_SECONDS: f64 = 0.5;
/// Owner fields pinned on every ticket (`_OWNER_KEYS`).
pub const OWNER_KEYS: [&str; 4] = [
    "profile_home",
    "session_id",
    "lease_id",
    "live_session_id",
];
/// Terminal receipt states (`_TERMINAL`).
pub const TERMINAL_STATUSES: [&str; 4] = ["settled", "failed", "cancelled", "ambiguous"];
/// States a waiter keeps polling (`_PENDING`).
pub const PENDING_STATUSES: [&str; 2] = ["queued", "claimed"];
/// All well-formed ticket states (pending + terminal).
pub const KNOWN_STATUSES: [&str; 6] = [
    "queued",
    "claimed",
    "settled",
    "failed",
    "cancelled",
    "ambiguous",
];

/// Errors from the mailbox surface. Refusals before admission are plain
/// values (upstream `ValueError`); transport/IO failures keep their cause.
#[derive(Debug, thiserror::Error)]
pub enum BotLiveDeliveryError {
    /// Owner pin, delivery id, message, or category failed validation.
    #[error("{0}")]
    Refused(String),
    /// A parsed ticket is not a JSON object or fails its shape check.
    #[error("{0}")]
    Ticket(String),
    /// This process cannot list, create, or lock inside the mailbox dir
    /// (upstream `MailboxUnusable`, a `PermissionError` subclass).
    #[error("bot mailbox directory is not usable: {0}")]
    MailboxUnusable(String),
    /// Filesystem failure with its cause.
    #[error("bot mailbox io: {0}")]
    Io(#[from] io::Error),
}

/// The pinned live-owner identity (`_owner` result).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveOwner {
    pub profile_home: String,
    pub session_id: String,
    pub lease_id: String,
    pub live_session_id: String,
}

/// Upstream `_delivery_id`: 32-64 lowercase hex characters.
pub fn validate_delivery_id(value: &str) -> Result<String, BotLiveDeliveryError> {
    let ok_len = (32..=64).contains(&value.len());
    let ok_hex = !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || ('a'..=b'f').contains(&b));
    if ok_len && ok_hex {
        Ok(value.to_string())
    } else {
        Err(BotLiveDeliveryError::Refused(
            "delivery id must be 32 to 64 lowercase hex characters".to_string(),
        ))
    }
}

/// Upstream `_root`: `<home>/runtime/bot_live_delivery` (no canonicalization;
/// the owner check resolves both sides where the filesystem allows it).
pub fn mailbox_root(home: &Path) -> PathBuf {
    home.join("runtime").join(DELIVERY_DIR_NAME)
}

/// Upstream `_owner`: pin the four owner keys and refuse a foreign home. An
/// empty `session_id`/`live_session_id` is the discovered "no Bot Chat yet"
/// state the authority creates on first delivery; every other field must be a
/// non-empty string and `profile_home` must equal the resolved home.
pub fn validate_owner(
    home: &Path,
    profile_home: &str,
    session_id: &str,
    lease_id: &str,
    live_session_id: &str,
) -> Result<LiveOwner, BotLiveDeliveryError> {
    if profile_home.is_empty() || lease_id.is_empty() {
        return Err(BotLiveDeliveryError::Refused(
            "owner requires profile_home, session_id, lease_id and live_session_id".to_string(),
        ));
    }
    let owner = LiveOwner {
        profile_home: profile_home.to_string(),
        session_id: session_id.to_string(),
        lease_id: lease_id.to_string(),
        live_session_id: live_session_id.to_string(),
    };
    // Canonical comparison: resolve symlinks (e.g. macOS /tmp) on both sides
    // when the paths exist; fall back to a lexical check for homes (like the
    // authority door) that have no receipts yet.
    let home_canon = match home.canonicalize() {
        Ok(p) => p.to_string_lossy().into_owned(),
        Err(_) => home.to_string_lossy().into_owned(),
    };
    let owner_canon = match Path::new(&owner.profile_home).canonicalize() {
        Ok(p) => p.to_string_lossy().into_owned(),
        Err(_) => owner.profile_home.clone(),
    };
    if owner_canon != home_canon {
        return Err(BotLiveDeliveryError::Refused(
            "owner belongs to a different profile home".to_string(),
        ));
    }
    Ok(owner)
}

/// Whether a receipt state keeps a waiter polling (upstream `_PENDING`).
pub fn receipt_is_pending(status: &str) -> bool {
    PENDING_STATUSES.contains(&status)
}

/// Whether a receipt state is terminal (upstream `_TERMINAL`).
pub fn receipt_is_terminal(status: &str) -> bool {
    TERMINAL_STATUSES.contains(&status)
}

/// Upstream `_ticket_shape_error`: why a parsed ticket is unusable by the
/// scans, or `None` when well-formed. A ticket that parses as JSON but lost a
/// field (truncated rewrite, foreign writer, hand edit) must never wedge a
/// directory scan with `KeyError`/`TypeError`.
pub fn ticket_shape_error(path: &Path, record: &serde_json::Value) -> Option<String> {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let obj = record.as_object()?;
    if obj.get("delivery_id").and_then(|v| v.as_str()) != Some(stem.as_str())
        || obj.get("id").and_then(|v| v.as_str()) != Some(stem.as_str())
    {
        return Some("id does not match filename".to_string());
    }
    match obj.get("status").and_then(|v| v.as_str()) {
        Some(status) if KNOWN_STATUSES.contains(&status) => {}
        other => return Some(format!("unknown status {other:?}")),
    }
    for key in ["created_at", "sequence"] {
        let n = if key == "sequence" {
            obj.get("sequence").or_else(|| obj.get("created_at"))
        } else {
            obj.get(key)
        };
        match n {
            Some(v) if v.is_i64() || v.is_u64() => {}
            _ => return Some("created_at/sequence are not integers".to_string()),
        }
    }
    match obj.get("owner") {
        Some(serde_json::Value::Object(owner)) => {
            for key in OWNER_KEYS {
                match owner.get(key).and_then(|v| v.as_str()) {
                    Some(v) if !v.is_empty() => {}
                    _ => return Some("owner pin is incomplete".to_string()),
                }
            }
            None
        }
        _ => Some("owner pin is incomplete".to_string()),
    }
}

/// Ensure the mailbox dir exists, owner-only on POSIX, with a `.lock` file.
/// Returns the lock path. Mirrors upstream `_prepare` (create/harden/lock
/// path); the hardening-failure policy matches: a chmod failure for a dir
/// another uid owns refuses the mailbox, while a foreign-ACL denial the
/// process can still use logs a warning and continues.
pub fn ensure_mailbox_dir(home: &Path) -> Result<PathBuf, BotLiveDeliveryError> {
    let root = mailbox_root(home);
    let created = !root.is_dir();
    fs::create_dir_all(root.parent().unwrap_or(&root)).map_err(BotLiveDeliveryError::Io)?;
    fs::create_dir_all(&root).map_err(|e| map_unusable(&root, e))?;
    #[cfg(unix)]
    {
        if let Err(e) = fs::set_permissions(&root, fs::Permissions::from_mode(0o700)) {
            let foreign = fs::metadata(&root)
                .and_then(|m| {
                    use std::os::unix::fs::MetadataExt;
                    Ok(m.uid() != unsafe { libc::getuid() })
                })
                .unwrap_or(false);
            if foreign {
                return Err(BotLiveDeliveryError::MailboxUnusable(format!(
                    "{}: {e}",
                    root.display()
                )));
            }
            log::warn!(
                "bot_live_delivery: could not harden mailbox directory {} ({e})",
                root.display()
            );
        }
    }
    if created {
        if let Some(parent) = root.parent() {
            hermes_utils::atomic::fsync_directory(parent);
            if let Some(grand) = parent.parent() {
                hermes_utils::atomic::fsync_directory(grand);
            }
        }
    }
    let lock = root.join(".lock");
    {
        let mut opts = OpenOptions::new();
        opts.create(true).write(true);
        #[cfg(unix)]
        opts.mode(0o600);
        opts.open(&lock).map_err(|e| map_unusable(&root, e))?;
    }
    Ok(lock)
}

fn map_unusable(root: &Path, e: io::Error) -> BotLiveDeliveryError {
    if matches!(
        e.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
    ) {
        BotLiveDeliveryError::MailboxUnusable(format!("{}: {e}", root.display()))
    } else {
        BotLiveDeliveryError::Io(e)
    }
}

/// Held exclusive lock on the mailbox `.lock` file (upstream `_locked`).
/// Released on drop.
pub struct MailboxGuard {
    /// The mailbox dir the lock protects.
    pub root: PathBuf,
    _file: File,
}

impl MailboxGuard {
    /// Hold the mailbox dir lock. A dir this token cannot use raises
    /// `MailboxUnusable`; errors inside the body pass through to the caller.
    pub fn hold(home: &Path) -> Result<Self, BotLiveDeliveryError> {
        let lock_path = ensure_mailbox_dir(home)?;
        let root = mailbox_root(home);
        let mut opts = OpenOptions::new();
        opts.read(true).write(true).create(false);
        let file = opts.open(&lock_path).map_err(|e| map_unusable(&root, e))?;
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            // SAFETY: `file` owns a valid fd for the whole guard lifetime.
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
                return Err(map_unusable(&root, io::Error::last_os_error()));
            }
        }
        Ok(Self { root, _file: file })
    }
}

#[cfg(unix)]
impl Drop for MailboxGuard {
    fn drop(&mut self) {
        use std::os::unix::io::AsRawFd;
        // SAFETY: fd is valid until `self._file` drops after this call.
        unsafe {
            libc::flock(self._file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

/// Upstream `_read`: exact-id read. Absent files yield `None`; unreadable or
/// non-object JSON raises (callers fail closed). A UTF-8 BOM is tolerated.
pub fn read_record(path: &Path) -> Result<Option<serde_json::Value>, BotLiveDeliveryError> {
    let raw = match fs::read(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(BotLiveDeliveryError::Io(e)),
    };
    let raw = raw
        .strip_prefix(b"\xEF\xBB\xBF")
        .map_or(raw.as_slice(), |v| v);
    let value: serde_json::Value = serde_json::from_slice(raw)
        .map_err(|e| BotLiveDeliveryError::Ticket(format!("ticket {} is not JSON: {e}", path.display())))?;
    if !value.is_object() {
        return Err(BotLiveDeliveryError::Ticket(format!(
            "ticket {} is not a JSON object",
            path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
        )));
    }
    Ok(Some(value))
}

/// Upstream `_write`: atomic JSON receipt, owner-only, directory synced.
pub fn write_record(path: &Path, record: &serde_json::Value) -> Result<(), BotLiveDeliveryError> {
    hermes_utils::atomic::atomic_json_write(path, record, 0, Some(0o600), true)
        .map_err(BotLiveDeliveryError::Io)
}

/// Map a published receipt to its waiter-visible state: older owners used the
/// transitional `canonical` spelling; publication/recovery updates it, and a
/// reader never dials the owner just to inspect its receipt.
fn published_status(record: &serde_json::Value) -> Option<&str> {
    let status = record.get("status")?.as_str()?;
    if status == "canonical" && record.get("admission_id").is_some() {
        Some("queued")
    } else {
        Some(status)
    }
}

/// Whether the mapped status keeps a waiter polling.
pub fn published_is_pending(record: &serde_json::Value) -> bool {
    published_status(record).is_some_and(receipt_is_pending)
}

/// Upstream `read_delivery_result`: admission/claim/terminal state without
/// waiting or deleting its receipt. Joins the writer's lock so a local
/// poller never opens a partially rewritten file.
pub fn read_delivery_result(
    home: &Path,
    delivery_id: &str,
) -> Result<Option<serde_json::Value>, BotLiveDeliveryError> {
    let key = validate_delivery_id(delivery_id)?;
    if !mailbox_root(home).is_dir() {
        return Ok(None);
    }
    let guard = MailboxGuard::hold(home)?;
    let record = read_record(&guard.root.join(format!("{key}.json")))?;
    Ok(record.map(|mut r| {
        if r.get("status").and_then(|v| v.as_str()) == Some("canonical")
            && r.get("admission_id").is_some()
        {
            if let Some(obj) = r.as_object_mut() {
                obj.insert(
                    "status".to_string(),
                    serde_json::Value::String("queued".to_string()),
                );
            }
        }
        r
    }))
}

/// Upstream `_poll_receipt`: a waiter's unlocked read of the receipt file the
/// owner republishes when the admission settles (and on restart recovery).
/// Never an authority RPC.
pub fn poll_receipt(
    home: &Path,
    delivery_id: &str,
) -> Result<Option<serde_json::Value>, BotLiveDeliveryError> {
    let key = validate_delivery_id(delivery_id)?;
    let record = read_record(&mailbox_root(home).join(format!("{key}.json")))?;
    Ok(record.map(|mut r| {
        if r.get("status").and_then(|v| v.as_str()) == Some("canonical")
            && r.get("admission_id").is_some()
        {
            if let Some(obj) = r.as_object_mut() {
                obj.insert(
                    "status".to_string(),
                    serde_json::Value::String("queued".to_string()),
                );
            }
        }
        r
    }))
}

fn now_ns() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

/// Upstream `cancel_queued_delivery`: cancel an ownerless queued receipt
/// without racing a consumer's claim. A claim or terminal result that won the
/// mailbox lock is returned unchanged, as is an authority admission (only the
/// authority may settle its FIFO entry).
pub fn cancel_queued_delivery(
    home: &Path,
    delivery_id: &str,
    error: &str,
    reason: &str,
) -> Result<Option<serde_json::Value>, BotLiveDeliveryError> {
    let key = validate_delivery_id(delivery_id)?;
    let guard = MailboxGuard::hold(home)?;
    let path = guard.root.join(format!("{key}.json"));
    let Some(mut record) = read_record(&path)? else {
        return Ok(None);
    };
    let status = record.get("status").and_then(|v| v.as_str()).unwrap_or("");
    if status != "queued" || record.get("admission_id").is_some() {
        return Ok(Some(record));
    }
    if let Some(obj) = record.as_object_mut() {
        obj.insert(
            "status".to_string(),
            serde_json::Value::String("cancelled".to_string()),
        );
        obj.insert(
            "reply".to_string(),
            serde_json::Value::String(String::new()),
        );
        obj.insert(
            "error".to_string(),
            serde_json::Value::String(error.to_string()),
        );
        obj.insert(
            "reason".to_string(),
            serde_json::Value::String(reason.to_string()),
        );
        obj.insert(
            "completed_at".to_string(),
            serde_json::Value::from(now_ns()),
        );
    }
    write_record(&path, &record)?;
    Ok(Some(record))
}

/// Notification channel for a delivery (upstream `notification_category`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NotificationCategory {
    /// Upstream `"result"` (default; no extra envelope key).
    #[default]
    Result,
    /// Upstream `"diagnostic"` (extra `notification_category` key).
    Diagnostic,
}

impl NotificationCategory {
    /// Upstream `_door` validation: only `result` and `diagnostic` exist.
    pub fn parse(value: &str) -> Result<Self, BotLiveDeliveryError> {
        match value {
            "result" => Ok(Self::Result),
            "diagnostic" => Ok(Self::Diagnostic),
            _ => Err(BotLiveDeliveryError::Refused(
                "invalid notification category".to_string(),
            )),
        }
    }
}

/// The authority-door envelope (`_door` params). The actual
/// `bot_relay.deliver` / `bot_relay.settle` RPC belongs to the gateway crate;
/// this struct builds and validates the exact payload it sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoorParams {
    pub id: String,
    pub profile: String,
    pub message: String,
    pub session_id: Option<String>,
    pub author: Option<serde_json::Value>,
    pub category: NotificationCategory,
}

impl DoorParams {
    /// Upstream `_door` envelope: validated id, `profile` from the home dir
    /// name (`"default"` unless the home sits under `profiles/`), optional
    /// empty-tip `session_id` omission, and optional author passthrough.
    pub fn build(
        home: &Path,
        owner: &LiveOwner,
        message: &str,
        delivery_id: &str,
        author: Option<serde_json::Value>,
        category: NotificationCategory,
    ) -> Result<Self, BotLiveDeliveryError> {
        let id = validate_delivery_id(delivery_id)?;
        // Upstream `_door` pins via `_owner`: refuse a foreign home here too.
        validate_owner(
            home,
            &owner.profile_home,
            &owner.session_id,
            &owner.lease_id,
            &owner.live_session_id,
        )?;
        let profile = match (home.parent(), home.file_name()) {
            (Some(parent), Some(name))
                if parent.file_name().and_then(|s| s.to_str()) == Some("profiles") =>
            {
                name.to_string_lossy().into_owned()
            }
            _ => "default".to_string(),
        };
        Ok(Self {
            id,
            profile,
            message: message.to_string(),
            session_id: (!owner.session_id.is_empty()).then(|| owner.session_id.clone()),
            author,
            category,
        })
    }

    /// The JSON dict the authority RPC receives (upstream `_door` params).
    pub fn to_json(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        map.insert("id".to_string(), serde_json::Value::from(self.id.clone()));
        map.insert(
            "profile".to_string(),
            serde_json::Value::from(self.profile.clone()),
        );
        map.insert(
            "message".to_string(),
            serde_json::Value::from(self.message.clone()),
        );
        if let Some(session_id) = &self.session_id {
            map.insert(
                "session_id".to_string(),
                serde_json::Value::from(session_id.clone()),
            );
        }
        if let Some(author) = &self.author {
            map.insert("author".to_string(), author.clone());
        }
        if self.category == NotificationCategory::Diagnostic {
            map.insert(
                "notification_category".to_string(),
                serde_json::Value::from("diagnostic"),
            );
        }
        serde_json::Value::Object(map)
    }
}

/// Upstream `PreDialError`: the authority call died before its RPC reached
/// the socket, so nothing was admitted and the sender may safely retry.
/// A `ValueError` like the "authority is not ready" refusals it wraps.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct PreDialError(pub String);

impl PreDialError {
    /// Upstream contract: a pre-dial death is a definite no-send, never the
    /// ambiguous post-admission state that orders "do not resend".
    pub fn is_definite_no_send(&self) -> bool {
        true
    }
}
