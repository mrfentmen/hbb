//! Cron calls published for plugins: ensure one named job exists, and read the
//! platforms a cron delivery would use right now.
//!
//! PARITY: `cron/plugin_api.py` @ a6d60ed. Upstream behavior test:
//! `tests/cron/test_cron_plugin_api.py`.
//!
//! The module is published whole (plugins may call it without a `ctx`), so it
//! owns the gates, exact name matching, ambiguity, registration retry contract,
//! `~`/`$VAR` expansion and platform result shape. The job store, active
//! scheduler provider, delivery resolver and profile/secret scope are supplied
//! by their owning lanes through [`PluginApiServices`]; no implementation or
//! fixture is selected here.
//!
//! Divergences (RULES §2):
//! - `delivery_platforms` returns `Option<Vec<String>>`: `None` is the upstream
//!   `None`, `Some(vec![])` is the empty tuple (delivers nowhere).
//! - `name` is typed `&str`, so a non-string is refused by the caller instead
//!   of by a runtime `ValueError`.
//! - Home expansion covers `~`, `$VAR` and `${VAR}` once, as upstream; `~user`
//!   forms are left alone.
//! - `ctx.cron_delivery_platforms()` lives in the gateway lane; this crate is
//!   the published module the host calls into.

use std::env;
use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

/// The job fields this API reads; the store returns normalized records, as
/// upstream's `map(_normalize_job_record, load_jobs())` does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub schedule: String,
    pub schedule_display: String,
    pub enabled: bool,
    pub repeat: Option<i64>,
    pub deliver: Option<String>,
    pub enabled_toolsets: Vec<String>,
}

impl Job {
    fn id(&self) -> &str {
        &self.id
    }
}

/// Fields forwarded to `jobs.create_job` for a missing named job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateJobRequest {
    pub name: String,
    pub prompt: String,
    pub schedule: String,
    pub repeat: Option<i64>,
    pub deliver: Option<String>,
    pub enabled_toolsets: Option<Vec<String>>,
}

/// One delivery target; only `platform` crosses this API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryTarget {
    pub platform: String,
    pub chat_id: String,
}

/// A provider's first-trigger registration failure, without provider details.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistrationFailure {
    pub type_name: String,
    pub message: String,
}

/// `cron.jobs.AmbiguousJobReference`: a name matched more than one job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmbiguousJobReference {
    pub reference: String,
    pub matches: Vec<String>,
}

impl fmt::Display for AmbiguousJobReference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Job name '{}' is ambiguous — matches {} jobs: {}. Use the job ID instead.",
            self.reference,
            self.matches.len(),
            self.matches.join(", ")
        )
    }
}

impl Error for AmbiguousJobReference {}

/// `cron.scheduler.CronSchedulerRegistrationError`: the job is saved, only the
/// external trigger is missing. Do not create a duplicate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronSchedulerRegistrationError {
    pub job: Job,
    pub cause_type: String,
    pub cause_message: String,
}

impl CronSchedulerRegistrationError {
    pub fn user_message(&self) -> String {
        let label = if self.job.name.is_empty() {
            self.job.id.as_str()
        } else {
            self.job.name.as_str()
        };
        format!(
            "Saved cron job '{label}', but couldn't register it with the external scheduler yet. \
             The job is kept — don't re-create it; pause/resume or edit it (e.g. via /cron) to retry registration."
        )
    }

    pub fn to_dict(&self) -> serde_json::Map<String, serde_json::Value> {
        use serde_json::{json, Map, Value};
        let mut result = Map::new();
        result.insert("error".to_owned(), Value::String(self.to_string()));
        result.insert("job_id".to_owned(), Value::String(self.job.id.clone()));
        result.insert("job_saved".to_owned(), json!(true));
        result.insert("scheduler_registered".to_owned(), json!(false));
        result.insert("retry_create".to_owned(), json!(false));
        result
    }
}

impl fmt::Display for CronSchedulerRegistrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Cron job '{}' was saved, but its first scheduler registration failed ({}). \
             Do not create a duplicate. Pause/resume or update the job to retry registration.",
            self.job.id, self.cause_type
        )
    }
}

impl Error for CronSchedulerRegistrationError {}

/// A profile-scope refusal (a hosted activity cannot act for another profile).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopeError {
    ProfileSwitchRefused,
    Other(String),
}

impl fmt::Display for ScopeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ProfileSwitchRefused => f.write_str("scope switch refused"),
            Self::Other(message) => f.write_str(message),
        }
    }
}

impl Error for ScopeError {}

/// Public failures of the two published calls.
#[derive(Debug)]
pub enum PluginApiError {
    InvalidName(String),
    HomeNotFound(PathBuf),
    HomeRequired,
    Ambiguous(AmbiguousJobReference),
    Registration(Box<CronSchedulerRegistrationError>),
    Scope(ScopeError),
    Store(String),
}

impl fmt::Display for PluginApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName(name) => write!(
                f,
                "job name must be non-empty with no leading or trailing whitespace, got {name}"
            ),
            Self::HomeNotFound(home) => {
                write!(f, "Hermes home does not exist: {}", home.display())
            }
            Self::HomeRequired => f.write_str("job_id is required when home is specified"),
            Self::Ambiguous(error) => error.fmt(f),
            Self::Registration(error) => error.fmt(f),
            Self::Scope(error) => error.fmt(f),
            Self::Store(message) => f.write_str(message),
        }
    }
}

impl Error for PluginApiError {}

/// The store, scheduler, delivery resolver and profile scope a plugin call
/// needs. `home` is the already-expanded explicit target, or `None` for the
/// active profile. `with_home_scope` must restore the caller's scope on return
/// and on error, exactly as upstream's `_home_scope` context manager does.
pub trait PluginApiServices {
    fn with_home_scope<T>(
        &self,
        home: Option<&Path>,
        f: impl FnOnce() -> Result<T, PluginApiError>,
    ) -> Result<T, PluginApiError>;

    fn list_jobs(
        &self,
        home: Option<&Path>,
        include_disabled: bool,
    ) -> Result<Vec<Job>, PluginApiError>;

    fn get_job(&self, home: Option<&Path>, id: &str) -> Result<Option<Job>, PluginApiError>;

    fn create_job(
        &self,
        home: Option<&Path>,
        request: &CreateJobRequest,
    ) -> Result<Job, PluginApiError>;

    fn register_job(&self, home: Option<&Path>, job: &Job) -> Result<(), RegistrationFailure>;

    fn resolve_delivery_targets(
        &self,
        home: Option<&Path>,
        job: &Job,
    ) -> Result<Vec<DeliveryTarget>, PluginApiError>;

    /// The firing run's own job, or `None` outside a run and in a delegated child.
    fn current_cron_execution_job(&self) -> Option<Job>;
}

/// `os.path.expandvars` on `$VAR` / `${VAR}` — one pass, never recursive.
fn expand_vars_once(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::new();
    let mut index = 0;
    while index < raw.len() {
        if bytes[index] == b'$' {
            if bytes.get(index + 1) == Some(&b'{') {
                if let Some(end) = raw[index + 2..].find('}') {
                    let close = index + 2 + end;
                    let name = &raw[index + 2..close];
                    let replacement =
                        env::var(name).unwrap_or_else(|_| raw[index..=close].to_owned());
                    out.push_str(&replacement);
                    index = close + 1;
                    continue;
                }
            } else if bytes
                .get(index + 1)
                .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
            {
                let mut end = index + 1;
                while bytes
                    .get(end)
                    .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
                {
                    end += 1;
                }
                let name = &raw[index + 1..end];
                let replacement = env::var(name).unwrap_or_else(|_| raw[index..end].to_owned());
                out.push_str(&replacement);
                index = end;
                continue;
            }
        }
        let character = raw[index..].chars().next().expect("non-empty suffix");
        out.push(character);
        index += character.len_utf8();
    }
    out
}

/// `hermes_constants._expand_hermes_home`: expandvars then expanduser.
pub fn expand_home(raw: &Path) -> PathBuf {
    let expanded = expand_vars_once(&raw.to_string_lossy());
    if expanded == "~" || expanded.starts_with("~/") {
        let user_home = env::var_os("HOME")
            .or_else(|| env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_default();
        let rest = expanded.strip_prefix('~').unwrap_or(&expanded);
        PathBuf::from(format!("{}{}", user_home.display(), rest))
    } else {
        PathBuf::from(expanded)
    }
}

fn resolved_home(home: Option<&Path>) -> Result<Option<PathBuf>, PluginApiError> {
    match home {
        None => Ok(None),
        Some(raw) => {
            let expanded = expand_home(raw);
            if !expanded.is_dir() {
                return Err(PluginApiError::HomeNotFound(expanded));
            }
            Ok(Some(expanded))
        }
    }
}

fn register<S: PluginApiServices>(
    services: &S,
    home: Option<&Path>,
    job: &Job,
) -> Result<Job, PluginApiError> {
    if !job.enabled {
        return Ok(job.clone());
    }
    match services.register_job(home, job) {
        Ok(()) => Ok(job.clone()),
        Err(failure) => Err(PluginApiError::Registration(Box::new(
            CronSchedulerRegistrationError {
                job: job.clone(),
                cause_type: failure.type_name,
                cause_message: failure.message,
            },
        ))),
    }
}

/// `ensure_named_job`: return the stored job named exactly `name`, creating and
/// registering it only when none exists.
pub fn ensure_named_job<S: PluginApiServices>(
    name: &str,
    request: &CreateJobRequest,
    home: Option<&Path>,
    services: &S,
) -> Result<Job, PluginApiError> {
    if name.is_empty() || name.trim() != name {
        return Err(PluginApiError::InvalidName(format!("{name:?}")));
    }
    let home = resolved_home(home)?;
    services.with_home_scope(home.as_deref(), || {
        let jobs = services.list_jobs(home.as_deref(), true)?;
        let matches: Vec<Job> = jobs.into_iter().filter(|job| job.name == name).collect();
        if matches.len() > 1 {
            return Err(PluginApiError::Ambiguous(AmbiguousJobReference {
                reference: name.to_owned(),
                matches: matches.iter().map(Job::id).map(str::to_owned).collect(),
            }));
        }
        if let Some(job) = matches.into_iter().next() {
            // An existing job is returned as stored: prompt and schedule are
            // not updated. An enabled one has its trigger re-registered.
            return register(services, home.as_deref(), &job);
        }
        let job = services.create_job(home.as_deref(), request)?;
        register(services, home.as_deref(), &job)
    })
}

/// `delivery_platforms`: lowercase platform names for one stored job or the
/// firing run, `None` when there is neither.
pub fn delivery_platforms<S: PluginApiServices>(
    job_id: Option<&str>,
    home: Option<&Path>,
    services: &S,
) -> Result<Option<Vec<String>>, PluginApiError> {
    if home.is_some() && job_id.is_none() {
        return Err(PluginApiError::HomeRequired);
    }
    let home = match home {
        None => None,
        Some(raw) => {
            let expanded = expand_home(raw);
            if !expanded.is_dir() {
                return Ok(None);
            }
            Some(expanded)
        }
    };
    let firing = if job_id.is_none() {
        services.current_cron_execution_job()
    } else {
        None
    };
    if job_id.is_none() && firing.is_none() {
        return Ok(None);
    }
    services.with_home_scope(home.as_deref(), || {
        let job = if let Some(id) = job_id {
            match services.get_job(home.as_deref(), id)? {
                Some(job) => job,
                None => return Ok(None),
            }
        } else if let Some(run) = firing {
            run
        } else {
            return Ok(None);
        };
        let targets = services.resolve_delivery_targets(home.as_deref(), &job)?;
        let mut platforms = Vec::new();
        for target in targets {
            let platform = target.platform.to_lowercase();
            if !platforms.contains(&platform) {
                platforms.push(platform);
            }
        }
        Ok(Some(platforms))
    })
}
