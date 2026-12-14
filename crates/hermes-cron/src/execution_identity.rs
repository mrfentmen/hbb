//! Which cron execution the current code runs inside, for plugins.
//! Port of `cron/execution_identity.py` @ a6d60ed (MIT, © Nous Research).
//!
//! The scheduler binds identity after winning the `claimed` → `running`
//! transition and clears it when the fire ends. Delegated children read
//! `None`: they are not the scheduled occurrence.
//!
//! Divergences (RULES §2):
//! - A thread-local replaces Python's `ContextVar`; threads that get an
//!   explicit `copy_context()` upstream must bind identity themselves here.
//! - Profile name and delegated-child state are supplied by the caller
//!   instead of reading process-global profile/delegation context. No fake
//!   default is inferred: the caller passes the real profile and flag.
//! - `_snapshot_delivery_job`'s small pure subset lives here rather than
//!   importing the unported `cron.scheduler_delivery` module. Non-string
//!   identity fields are stringified; missing fields become empty/None.

use std::cell::RefCell;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The seven plugin-facing fields of `cron.execution_identity.CronExecution`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CronExecution {
    pub job_id: String,
    pub job_name: String,
    pub execution_id: String,
    /// `builtin`, `direct`, a provider name, ...
    pub source: String,
    /// The occurrence fired; `None` for an off-schedule run.
    pub scheduled_instant: Option<String>,
    pub started_at: Option<String>,
    pub profile: String,
}

#[derive(Clone)]
struct BoundExecution {
    execution: CronExecution,
    delivery_job: Map<String, Value>,
}

thread_local! {
    static CURRENT: RefCell<Option<BoundExecution>> = const { RefCell::new(None) };
}

/// Restores the binding that was active before `enter_cron_execution`.
#[must_use = "dropping the guard restores the previous cron identity"]
pub struct ExecutionGuard {
    previous: Option<BoundExecution>,
}

impl Drop for ExecutionGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        CURRENT.with(|current| *current.borrow_mut() = previous);
    }
}

/// Bind this fire's identity from `record`, the running-transition ledger row.
pub fn enter_cron_execution(
    job: &Map<String, Value>,
    execution_id: &str,
    record: &Map<String, Value>,
    profile: &str,
) -> ExecutionGuard {
    let job_id = scalar_string(job.get("id"));
    let job_name = scalar_string(
        job.get("name")
            .filter(|value| is_truthy(value))
            .or_else(|| job.get("id")),
    );
    let profile = if profile.is_empty() {
        "default"
    } else {
        profile
    };
    let execution = CronExecution {
        job_id,
        job_name,
        execution_id: execution_id.to_owned(),
        source: scalar_string(record.get("source")),
        scheduled_instant: optional_string(record.get("scheduled_instant")),
        started_at: optional_string(record.get("started_at")),
        profile: profile.to_owned(),
    };
    let bound = BoundExecution {
        execution,
        delivery_job: snapshot_delivery_job(job),
    };
    let previous = CURRENT.with(|current| current.borrow_mut().replace(bound));
    ExecutionGuard { previous }
}

/// End a bound fire. `None` is a no-op, as upstream.
pub fn exit_cron_execution(token: Option<ExecutionGuard>) {
    drop(token);
}

/// `current_cron_execution`: identity of the firing job, or `None` outside a
/// cron run or inside a delegated child.
pub fn current_cron_execution(delegated_child: bool) -> Option<CronExecution> {
    if delegated_child {
        return None;
    }
    CURRENT.with(|current| {
        current
            .borrow()
            .as_ref()
            .map(|bound| bound.execution.clone())
    })
}

/// `_current_cron_execution_job`: delivery-relevant snapshot of the firing
/// job, or `None` outside a cron run or inside a delegated child.
pub fn current_cron_execution_job(delegated_child: bool) -> Option<Map<String, Value>> {
    if delegated_child {
        return None;
    }
    CURRENT.with(|current| {
        current
            .borrow()
            .as_ref()
            .map(|bound| bound.delivery_job.clone())
    })
}

/// `scheduler_delivery._snapshot_delivery_job`: capture only the fields used
/// by normal delivery so mid-run edits cannot affect hooks.
pub fn snapshot_delivery_job(job: &Map<String, Value>) -> Map<String, Value> {
    let mut snapshot = Map::new();
    snapshot.insert("id".to_owned(), Value::String(scalar_string(job.get("id"))));
    snapshot.insert(
        "name".to_owned(),
        Value::String(scalar_string(
            job.get("name")
                .filter(|value| is_truthy(value))
                .or_else(|| job.get("id")),
        )),
    );
    if let Some(deliver) = job.get("deliver") {
        let copied = match deliver {
            Value::Array(items) => Value::Array(items.clone()),
            other => other.clone(),
        };
        snapshot.insert("deliver".to_owned(), copied);
    }
    if let Some(origin) = job.get("origin") {
        let copied = match origin {
            Value::Object(map) => Value::Object(map.clone()),
            other => other.clone(),
        };
        snapshot.insert("origin".to_owned(), copied);
    }
    snapshot
}

fn optional_string(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_owned)
}

fn scalar_string(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
        Value::Number(number) => number.as_f64() != Some(0.0),
    }
}
