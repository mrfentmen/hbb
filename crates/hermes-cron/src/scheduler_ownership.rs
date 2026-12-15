//! Cron tick ownership: which home THIS process ticks, and who owns a run
//! (`cron/scheduler_ownership.py` @ a6d60ed).
//!
//! Upstream behavior test: `tests/hermes_cli/test_cron_run_scheduler_ownership.py`.
//! One gateway ticks every profile, so a process-global runtime-lock boolean
//! cannot answer "does the tick that owns this store come from us". Every
//! unknown probe answers "no": ownership is a certainty, never a guess.
//!
//! Divergences (RULES §2): process probes (runtime lock, PID liveness, active
//! cron scope) arrive as explicit data instead of reading Python ContextVars or
//! gateway globals; the caller applies pool/store reaping to the returned
//! departed keys; `hermes_home_key` uses `canonicalize` and lexical resolution
//! without `expanduser` until that helper is ported. PID start-time reuse
//! guards stay inside the injected liveness probe.
//!
//! The run-ownership half mirrors
//! `hermes_cli/web_routers/cron.py::_run_owned_by` (test row 174): a run inside
//! a long tool call writes no heartbeat, so the 300 s activity window alone
//! cannot distinguish it from a zombie.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use serde_json::Value;

/// `gateway/status.py:_RUNTIME_STATUS_STALE_TTL_S`.
pub const RUNTIME_STATUS_STALE_TTL_SECONDS: i64 = 120;
/// `hermes_cli/web_routers/cron.py:_OWNERSHIP_CLAIM_GRACE_SECONDS`.
pub const OWNERSHIP_CLAIM_GRACE_SECONDS: f64 = 5.0;
/// `hermes_cli/web_routers/cron.py:570` activity window.
const ACTIVITY_WINDOW_SECONDS: f64 = 300.0;
const LEGACY_STAMP_LEN: usize = 15; // YYYYmmdd_HHMMSS

/// Home keys and store keys this process no longer ticks. The caller reaps its
/// per-home parallel pools and store-health records with these
/// (`register_ticked_homes` calls `discard_parallel_pools` / `forget_stores`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DepartedHomes {
    pub home_keys: Vec<String>,
    pub store_keys: Vec<String>,
}

#[derive(Debug, Default)]
struct TickedHomes {
    homes: BTreeMap<String, PathBuf>,
    stores: BTreeMap<String, String>,
}

/// `_ticked_homes` / `_ticked_stores` behind one lock. Publish the served set
/// every ticker cycle; a home that leaves also loses its cron worker pool.
#[derive(Debug, Default)]
pub struct OwnershipState {
    inner: Mutex<TickedHomes>,
}

/// Inputs that upstream reads from the active scope and host globals.
#[derive(Debug, Clone, Default)]
pub struct ProfileContext {
    /// `get_hermes_home()` for the active cron scope.
    pub active_home: PathBuf,
    /// `_get_process_hermes_home()`: launch home for identity files.
    pub process_home: PathBuf,
    /// Install roots that publish the `default` profile label.
    pub default_homes: Vec<PathBuf>,
    /// `socket.gethostname()`, used by the claim liveness check.
    pub host: String,
}

/// Results of the host-gateway probes used by `live_gateway_ticking`.
/// `None` marks a failed probe, which must fail closed.
#[derive(Debug, Clone)]
pub struct GatewaySnapshot {
    pub owns_runtime_lock: Option<bool>,
    pub lock_active: Option<bool>,
    pub holder_pid: Option<i64>,
    pub record: Option<Value>,
    /// Injected clock for the `updated_at` freshness check.
    pub now: DateTime<Utc>,
}

impl OwnershipState {
    pub fn new() -> Self {
        Self::default()
    }

    /// `register_ticked_homes`: replace the published tick set and report what
    /// left. A store still reached by another ticked home keeps its state.
    pub fn register_ticked_homes(&self, homes: &[PathBuf]) -> DepartedHomes {
        let mut resolved = BTreeMap::new();
        let mut stores = BTreeMap::new();
        for home in homes {
            let key = hermes_home_key(home);
            resolved.insert(key.clone(), home.clone());
            stores.insert(key, store_key(home));
        }
        let mut state = self.inner.lock().expect("ticked-home lock poisoned");
        let departed: Vec<String> = state
            .homes
            .keys()
            .filter(|key| !resolved.contains_key(*key))
            .cloned()
            .collect();
        let mut departed_stores: BTreeSet<String> = departed
            .iter()
            .filter_map(|key| state.stores.get(key).cloned())
            .collect();
        departed_stores.retain(|store| !stores.values().any(|value| value == store));
        state.homes = resolved;
        state.stores = stores;
        drop(state);
        DepartedHomes {
            home_keys: departed,
            store_keys: departed_stores.into_iter().collect(),
        }
    }

    /// `ticked_homes`: snapshot of home key -> home path.
    pub fn ticked_homes(&self) -> BTreeMap<String, PathBuf> {
        self.inner
            .lock()
            .expect("ticked-home lock poisoned")
            .homes
            .clone()
    }

    /// `serves_profile`: THIS ticker covers `home` (default: active scope).
    pub fn serves_profile(&self, home: Option<&Path>, scope: &ProfileContext) -> bool {
        let target = home.unwrap_or(&scope.active_home);
        self.inner
            .lock()
            .expect("ticked-home lock poisoned")
            .homes
            .contains_key(&hermes_home_key(target))
    }

    /// `owns_cron_tick_for`: host gateway AND ticks this home. A failed lock
    /// probe is never treated as ownership.
    pub fn owns_cron_tick_for(
        &self,
        home: Option<&Path>,
        scope: &ProfileContext,
        owns_runtime_lock: Option<bool>,
    ) -> bool {
        owns_runtime_lock == Some(true) && self.serves_profile(home, scope)
    }

    /// `live_gateway_ticking`: the status record of ANOTHER live host gateway
    /// whose served set covers this home, else `None` for every unproven case.
    pub fn live_gateway_ticking(
        &self,
        home: Option<&Path>,
        scope: &ProfileContext,
        snapshot: &GatewaySnapshot,
    ) -> Option<Value> {
        if snapshot.owns_runtime_lock != Some(false) || snapshot.lock_active != Some(true) {
            return None;
        }
        let holder_pid = snapshot.holder_pid?;
        let record = snapshot.record.as_ref()?;
        let record_pid = record
            .as_object()
            .and_then(|obj| obj.get("pid"))
            .and_then(Value::as_i64);
        if record_pid != Some(holder_pid) {
            return None;
        }
        if runtime_status_is_stale(record, snapshot.now) {
            return None;
        }
        if record_serves_profile(record, home, scope) {
            Some(record.clone())
        } else {
            None
        }
    }
}

/// `hermes_constants.hermes_home_key`: resolved key for a profile home. Paths
/// on disk resolve symlinks; missing paths are normalized lexically.
pub fn hermes_home_key(path: &Path) -> String {
    normalize_case(resolve_home(path).to_string_lossy().into_owned())
}

/// `cron/store_health.store_key`: a symlinked `cron/` resolves elsewhere.
pub fn store_key(home: &Path) -> String {
    hermes_home_key(&home.join("cron"))
}

/// `gateway/status.py::_same_hermes_home`.
pub fn same_hermes_home(left: &Path, right: &Path) -> bool {
    hermes_home_key(left) == hermes_home_key(right)
}

/// `gateway/status.py::_profile_label_for_home`: `<root>/profiles/<name>` gets
/// its name; the install default gets `default`; anything else is unlabelled.
pub fn profile_label_for_home(home: &Path, default_homes: &[PathBuf]) -> Option<String> {
    let canonical = resolve_home(home);
    let label = canonical
        .parent()
        .and_then(|parent| parent.file_name())
        .and_then(|part| part.to_str());
    if label == Some("profiles") {
        let name = canonical.file_name()?.to_str()?;
        if is_profile_id(name) {
            return Some(name.to_owned());
        }
    }
    if default_homes
        .iter()
        .any(|default| same_hermes_home(&canonical, default))
    {
        Some("default".to_owned())
    } else {
        None
    }
}

/// `record_serves_profile`: a record from the holder's own home always proves
/// that home; another profile needs an explicit `served_profiles` entry.
pub fn record_serves_profile(record: &Value, home: Option<&Path>, scope: &ProfileContext) -> bool {
    let Some(obj) = record.as_object() else {
        return false;
    };
    let target = home.unwrap_or(&scope.active_home);
    let record_home = obj
        .get("hermes_home")
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| scope.process_home.clone());
    if same_hermes_home(&record_home, target) {
        return true;
    }
    let Some(served) = obj.get("served_profiles").and_then(Value::as_array) else {
        return false;
    };
    match profile_label_for_home(target, &scope.default_homes) {
        Some(label) => served
            .iter()
            .any(|value| value.as_str() == Some(label.as_str())),
        None => false,
    }
}

/// `gateway/status.py::runtime_status_is_stale`: missing, unparseable or older
/// than 120 s proves nothing about a live holder.
pub fn runtime_status_is_stale(record: &Value, now: DateTime<Utc>) -> bool {
    let Some(text) = record
        .as_object()
        .and_then(|obj| obj.get("updated_at"))
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
    else {
        return true;
    };
    match parse_iso_utc(text.trim()) {
        Some(stamp) => {
            now.signed_duration_since(stamp) > Duration::seconds(RUNTIME_STATUS_STALE_TTL_SECONDS)
        }
        None => true,
    }
}

/// `_claim_owner_is_dead`: only a proven death on THIS host shortens a claim
/// TTL. `adopted_by` overrides `by`; any unknown liveness fails closed.
pub fn claim_owner_is_dead<F>(claim: &Value, scope: &ProfileContext, pid_is_alive: F) -> bool
where
    F: FnOnce(i64) -> Option<bool>,
{
    let Some(owner) = claim_owner(claim) else {
        return false;
    };
    let parts: Vec<&str> = owner.split(':').collect();
    if parts.len() < 2
        || parts[1].is_empty()
        || !parts[1].bytes().all(|byte| byte.is_ascii_digit())
        || parts[0] != scope.host
    {
        return false;
    }
    let Ok(pid) = parts[1].parse::<i64>() else {
        return false;
    };
    pid_is_alive(pid) == Some(false)
}

/// A live claim from the execution ledger (`cron/executions.py`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Execution {
    pub id: String,
    pub job_id: String,
    pub status: String,
    pub claimed_at: String,
    pub pid: i64,
}

/// `cron/executions.py::live_inflight_execution`: newest non-`missed` attempt
/// in `claimed`/`running` under a live owner, else `None`. Read-only.
pub fn live_inflight_execution<'a, F>(
    executions: &'a [Execution],
    job_id: &str,
    pid_is_alive: F,
) -> Option<&'a Execution>
where
    F: Fn(i64) -> Option<bool>,
{
    executions
        .iter()
        .filter(|execution| execution.job_id == job_id && execution.status != "missed")
        .max_by(|left, right| {
            iso_epoch(&left.claimed_at)
                .unwrap_or(f64::MIN)
                .total_cmp(&iso_epoch(&right.claimed_at).unwrap_or(f64::MIN))
                .then_with(|| right.id.cmp(&left.id))
        })
        .filter(|execution| {
            matches!(execution.status.as_str(), "claimed" | "running")
                && pid_is_alive(execution.pid) == Some(true)
        })
}

/// A run row as the dashboard sees it (`SessionEntry.as_cron_row`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CronRunSession {
    pub id: String,
    pub source: Option<String>,
    pub cron_job_id: Option<String>,
    pub cron_execution_id: Option<String>,
    pub started_at: Option<f64>,
    pub last_active: Option<f64>,
    pub ended_at: Option<f64>,
}

/// `_run_owned_by`: the job's live attempt still owns this never-closed row.
/// A unified-runtime run names its execution exactly; a legacy row must have
/// started under the claim, so an older orphan stays a zombie.
pub fn run_is_scheduler_owned(session: &CronRunSession, inflight: Option<&Execution>) -> bool {
    let Some(inflight) = inflight.filter(|_| session.ended_at.is_none()) else {
        return false;
    };
    if let Some(id) = session
        .cron_execution_id
        .as_deref()
        .filter(|id| !id.is_empty())
    {
        return id == inflight.id;
    }
    let Some(started) = session.started_at else {
        return false;
    };
    iso_epoch(&inflight.claimed_at)
        .is_some_and(|claimed| started >= claimed - OWNERSHIP_CLAIM_GRACE_SECONDS)
}

/// `cron_run_scheduler_owned`: `scheduler_owned` for one row, `None` when it
/// is not a cron run. The caller passes the ledger read under the owner home.
pub fn cron_run_scheduler_owned(
    session: &CronRunSession,
    inflight: Option<&Execution>,
) -> Option<bool> {
    if session.source.as_deref() != Some("cron") {
        return None;
    }
    let job_id = session
        .cron_job_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| legacy_cron_run_job(&session.id))?;
    if session.ended_at.is_some() {
        return Some(false);
    }
    Some(
        inflight
            .filter(|execution| execution.job_id == job_id)
            .is_some_and(|execution| run_is_scheduler_owned(session, Some(execution))),
    )
}

/// `is_active` on the runs list: a 300 s activity window, not ownership.
pub fn run_is_active(session: &CronRunSession, now: f64) -> bool {
    session.ended_at.is_none()
        && now - session.last_active.or(session.started_at).unwrap_or(0.0) < ACTIVITY_WINDOW_SECONDS
}

/// `persistence/authority/bindings.py::legacy_cron_run_job`: the job id named
/// by `cron_<job>_<YYYYmmdd_HHMMSS>`, else `None`.
pub fn legacy_cron_run_job(session_id: &str) -> Option<String> {
    let rest = session_id.strip_prefix("cron_")?;
    let split = rest.len().checked_sub(LEGACY_STAMP_LEN)?;
    let (job, stamp) = rest.split_at(split);
    if !job.ends_with('_') {
        return None;
    }
    let bytes = stamp.as_bytes();
    if bytes[8] != b'_'
        || !bytes[..8].iter().all(|byte| byte.is_ascii_digit())
        || !bytes[9..].iter().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let job = &job[..job.len() - 1];
    if job.is_empty() {
        None
    } else {
        Some(job.to_owned())
    }
}

fn claim_owner(claim: &Value) -> Option<String> {
    let obj = claim.as_object()?;
    for key in ["adopted_by", "by"] {
        if let Some(value) = obj.get(key).filter(|value| value_truthy(value)) {
            return Some(match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            });
        }
    }
    None
}

fn value_truthy(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::Bool(true) => true,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(items) => !items.is_empty(),
    }
}

fn is_profile_id(name: &str) -> bool {
    let bytes = name.as_bytes();
    (1..=64).contains(&bytes.len())
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes[1..].iter().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_' || *byte == b'-'
        })
}

fn resolve_home(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical;
    }
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let mut resolved = PathBuf::new();
    for part in absolute.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            other => resolved.push(other.as_os_str()),
        }
    }
    resolved
}

fn normalize_case(text: String) -> String {
    #[cfg(windows)]
    {
        text.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        text
    }
}

fn parse_iso_utc(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .map(|stamp| stamp.with_timezone(&Utc))
        .ok()
        .or_else(|| {
            NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f")
                .ok()
                .map(|naive| naive.and_utc())
        })
}

fn iso_epoch(text: &str) -> Option<f64> {
    let stamp = parse_iso_utc(text.trim())?;
    Some(stamp.timestamp() as f64 + f64::from(stamp.timestamp_subsec_nanos()) / 1_000_000_000.0)
}
