//! Suggested cron jobs — port of `cron/suggestions.py` @ a6d60ed (MIT, © Nous Research).
//!
//! Upstream tests: `tests/cron/test_suggestions.py::TestStore`. A suggestion is a
//! pending spec the user accepts (creates the real job) or dismisses (latched by
//! `dedup_key` so it is never re-offered). Nothing auto-creates: consent first.
//!
//! Divergences (RULES §2):
//! - The profile home is a constructor argument resolved on every call, not a
//!   process-global override; a store built for a profile cannot leak another
//!   profile's suggestions. `Suggestions::with_file` pins an explicit store file.
//! - Job creation is injected as `create_job` because `cron.scheduler` and
//!   `cron.jobs` are not ported. This module never fabricates a job: on success
//!   the caller's real job value is returned, on failure the suggestion is
//!   latched accepted so a retry cannot create a second durable job.
//! - Non-object records in a persisted `suggestions` array are skipped instead
//!   of raising; the upstream store assumes every record is a dict.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use chrono::Local;
use serde_json::{json, Map, Value};
use thiserror::Error;

/// `_MAX_PENDING` / `MAX_PENDING`: cap on pending suggestions.
pub const MAX_PENDING: usize = 5;
pub const PENDING: &str = "pending";
pub const ACCEPTED: &str = "accepted";
pub const DISMISSED: &str = "dismissed";

const VALID_SOURCES: [&str; 4] = ["catalog", "blueprint", "usage", "integration"];

/// Protects load → modify → save cycles, as upstream's `_suggestions_lock`.
static LOCK: Mutex<()> = Mutex::new(());
static ID_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub enum SuggestionError {
    #[error("unknown suggestion source: {0:?}")]
    UnknownSource(String),
    #[error("title and dedup_key are required")]
    MissingRequired,
    #[error("job creation failed: {0}")]
    JobCreation(String),
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// A per-profile suggestion store. Methods resolve their file at CALL time.
#[derive(Debug, Clone)]
pub struct Suggestions {
    home: PathBuf,
    file: Option<PathBuf>,
}

impl Suggestions {
    /// Store anchored on a profile home: `<home>/cron/suggestions.json`.
    pub fn new(home: impl Into<PathBuf>) -> Self {
        Self {
            home: home.into(),
            file: None,
        }
    }

    /// Explicit store file; wins over any profile home.
    pub fn with_file(file: impl Into<PathBuf>) -> Self {
        Self {
            home: PathBuf::new(),
            file: Some(file.into()),
        }
    }

    fn current_file(&self) -> PathBuf {
        self.file
            .clone()
            .unwrap_or_else(|| self.home.join("cron").join("suggestions.json"))
    }

    /// `load_suggestions`: all records, any status. Corrupt stores start empty.
    pub fn load_suggestions(&self) -> Vec<Map<String, Value>> {
        let path = self.current_file();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Vec::new(),
            Err(e) => {
                log::warn!("suggestions.json unreadable ({e}); starting empty");
                return Vec::new();
            }
        };
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let value = match serde_json::from_str::<Value>(text) {
            Ok(value) => value,
            Err(e) => {
                log::warn!("suggestions.json unreadable ({e}); starting empty");
                return Vec::new();
            }
        };
        let items = match value {
            Value::Array(items) => items,
            Value::Object(mut object) => match object.remove("suggestions") {
                Some(Value::Array(items)) => items,
                _ => {
                    log::warn!("suggestions.json malformed; starting empty");
                    return Vec::new();
                }
            },
            _ => {
                log::warn!("suggestions.json malformed; starting empty");
                return Vec::new();
            }
        };
        items
            .into_iter()
            .filter_map(|item| match item {
                Value::Object(record) => Some(record),
                _ => None,
            })
            .collect()
    }

    /// `list_pending`: pending records in creation order (oldest first).
    pub fn list_pending(&self) -> Vec<Map<String, Value>> {
        self.load_suggestions()
            .into_iter()
            .filter(|s| str_field(s, "status") == Some(PENDING))
            .collect()
    }

    /// `add_suggestion`: returns `None` when skipped — the `dedup_key` was
    /// already decided or pending, or the pending list is full.
    pub fn add_suggestion(
        &self,
        title: &str,
        description: &str,
        source: &str,
        job_spec: &Map<String, Value>,
        dedup_key: &str,
    ) -> Result<Option<Map<String, Value>>, SuggestionError> {
        if !VALID_SOURCES.contains(&source) {
            return Err(SuggestionError::UnknownSource(source.to_owned()));
        }
        let title = title.trim();
        let dedup_key = dedup_key.trim();
        if title.is_empty() || dedup_key.is_empty() {
            return Err(SuggestionError::MissingRequired);
        }

        with_lock(|| {
            let mut suggestions = self.load_suggestions();
            let decided = suggestions.iter().any(|s| {
                str_field(s, "dedup_key") == Some(dedup_key)
                    && matches!(
                        str_field(s, "status"),
                        Some(status)
                            if status == PENDING || status == ACCEPTED || status == DISMISSED
                    )
            });
            if decided {
                return Ok(None);
            }
            if suggestions
                .iter()
                .filter(|s| str_field(s, "status") == Some(PENDING))
                .count()
                >= MAX_PENDING
            {
                log::info!("Suggestion backlog full ({MAX_PENDING}); dropping {title:?}");
                return Ok(None);
            }

            let record = json!({
                "id": new_id(),
                "title": title,
                "description": description.trim(),
                "source": source,
                "job_spec": job_spec,
                "dedup_key": dedup_key,
                "status": PENDING,
                "created_at": now_iso(),
            });
            let record = record.as_object().cloned().expect("record is an object");
            suggestions.push(record.clone());
            self.save_raw(&suggestions)?;
            Ok(Some(record))
        })
    }

    /// `get_suggestion`: resolve by id, 1-based pending index, or exact
    /// case-insensitive title.
    pub fn get_suggestion(&self, reference: &str) -> Option<Map<String, Value>> {
        let suggestions = self.load_suggestions();
        if let Some(s) = suggestions
            .iter()
            .find(|s| str_field(s, "id") == Some(reference))
        {
            return Some(s.clone());
        }
        if !reference.is_empty() && reference.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(index) = reference.parse::<usize>() {
                if index > 0 {
                    let pending: Vec<&Map<String, Value>> = suggestions
                        .iter()
                        .filter(|s| str_field(s, "status") == Some(PENDING))
                        .collect();
                    if let Some(s) = pending.get(index - 1) {
                        return Some((*s).clone());
                    }
                }
            }
        }
        let reference = reference.to_lowercase();
        suggestions
            .iter()
            .find(|s| {
                str_field(s, "title")
                    .is_some_and(|title| title.to_lowercase() == reference)
            })
            .cloned()
    }

    /// `dismiss_suggestion`: latched — never re-offered for its `dedup_key`.
    pub fn dismiss_suggestion(&self, reference: &str) -> Result<bool, SuggestionError> {
        match self.get_suggestion(reference) {
            Some(s) => self.set_status(str_field(&s, "id").unwrap_or_default(), DISMISSED),
            None => Ok(false),
        }
    }

    /// `accept_suggestion`: create the real job from `job_spec` through the
    /// caller's `create_job`; `origin` is merged only when absent. Returns the
    /// job, or `None` when not found / not pending.
    pub fn accept_suggestion<F, E>(
        &self,
        reference: &str,
        origin: Option<&Map<String, Value>>,
        create_job: F,
    ) -> Result<Option<Value>, SuggestionError>
    where
        F: FnOnce(&Map<String, Value>) -> Result<Value, E>,
        E: std::fmt::Display,
    {
        let Some(s) = self.get_suggestion(reference) else {
            return Ok(None);
        };
        if str_field(&s, "status") != Some(PENDING) {
            return Ok(None);
        }
        let id = str_field(&s, "id").unwrap_or_default().to_owned();
        let mut spec = s
            .get("job_spec")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        if let Some(origin) = origin {
            if !spec.contains_key("origin") {
                spec.insert("origin".to_owned(), Value::Object(origin.clone()));
            }
        }

        let job = match create_job(&spec) {
            Ok(job) => job,
            Err(e) => {
                // The job is already durable: latch so retry cannot duplicate it.
                self.set_status(&id, ACCEPTED)?;
                return Err(SuggestionError::JobCreation(e.to_string()));
            }
        };
        self.set_status(&id, ACCEPTED)?;
        Ok(Some(job))
    }

    /// `clear_resolved`: drop ACCEPTED records only; DISMISSED stays latched.
    pub fn clear_resolved(&self) -> Result<usize, SuggestionError> {
        with_lock(|| {
            let suggestions = self.load_suggestions();
            let kept: Vec<Map<String, Value>> = suggestions
                .iter()
                .filter(|s| str_field(s, "status") != Some(ACCEPTED))
                .cloned()
                .collect();
            let removed = suggestions.len() - kept.len();
            if removed > 0 {
                self.save_raw(&kept)?;
            }
            Ok(removed)
        })
    }

    fn set_status(&self, id: &str, status: &str) -> Result<bool, SuggestionError> {
        with_lock(|| {
            let mut suggestions = self.load_suggestions();
            let found = suggestions
                .iter()
                .position(|s| str_field(s, "id") == Some(id));
            let Some(index) = found else {
                return Ok(false);
            };
            let record = &mut suggestions[index];
            record.insert("status".to_owned(), Value::String(status.to_owned()));
            record.insert("resolved_at".to_owned(), Value::String(now_iso()));
            self.save_raw(&suggestions)?;
            Ok(true)
        })
    }

    fn save_raw(&self, suggestions: &[Map<String, Value>]) -> Result<(), SuggestionError> {
        let path = self.current_file();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let payload = json!({"suggestions": suggestions, "updated_at": now_iso()});
        atomic_write_json(&path, &payload)?;
        Ok(())
    }
}

fn with_lock<T>(action: impl FnOnce() -> Result<T, SuggestionError>) -> Result<T, SuggestionError> {
    let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    action()
}

fn str_field<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record.get(key).and_then(Value::as_str)
}

fn now_iso() -> String {
    Local::now().to_rfc3339()
}

/// `uuid.uuid4().hex[:12]` equivalent: 12 hex chars, unique across calls and
/// processes (no uuid crate in the pinned workspace).
fn new_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or_default();
    let counter = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let seed = nanos ^ ((std::process::id() as u64) << 32);
    format!("{:08x}{:04x}", seed as u32, counter as u16)
}

/// Temp file beside the target, 0600, fsynced, renamed into place, then the
/// directory is fsynced — mirrors `utils.atomic_json_write(path, ..., 0o600)`.
fn atomic_write_json(path: &Path, data: &Value) -> io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("suggestions");
    let (temp_path, mut file) = loop {
        let n = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = dir.join(format!(".{stem}.{}.{n:08x}.tmp", std::process::id()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&candidate) {
            Ok(file) => break (candidate, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };

    serde_json::to_writer_pretty(&mut file, data).map_err(io::Error::other)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    drop(file);
    #[cfg(unix)]
    fs::set_permissions(&temp_path, fs::Permissions::from_mode(0o600))?;
    if let Err(e) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(e);
    }
    #[cfg(unix)]
    if let Ok(dir_file) = File::open(dir) {
        let _ = dir_file.sync_all();
    }
    Ok(())
}
