//! Port of `gateway/session_ancillary.py` @ a6d60ed (698 LOC).
//!
//! Desktop/Ink projections of existing owner state plus the session-scoped
//! process verbs. Nothing here starts a server, constructs a manager, recovers
//! a process, or executes on a read: every external object enters as data or
//! through a caller-supplied seam. This crate keeps the observable half —
//! the handler table, param validation, refusal reasons, roster/process
//! projections, compression lineage, upload-source reachability and the MCP
//! reload decision. The Python `asyncio.to_thread` / event-lock / thread-bound
//! scope plumbing has no Rust equivalent at this layer; callers own locking.
//!
//! Upstream imports `hermes_constants` and `persistence_assembly` only for
//! store-scope identity; here a store scope is an ordinary string key, so no
//! environment or home is read.

use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

/// Upstream `_SUBAGENT_FIELDS`: the projected `subagent.list` columns.
pub const SUBAGENT_FIELDS: [&str; 11] = [
    "subagent_id",
    "parent_id",
    "depth",
    "goal",
    "delegation_id",
    "model",
    "started_at",
    "status",
    "tool_count",
    "last_tool",
    "accepting_steer",
];
/// Upstream `_TAIL_BYTES`: the `subagent.tail` read window.
pub const TAIL_BYTES: u64 = 16_384;
/// Upstream `_PROCESS_TAIL_CHARS`: the dock's `output_tail` window.
pub const PROCESS_TAIL_CHARS: usize = 32_768;
/// Upstream `p.command[:200]` cap.
pub const COMMAND_CAP: usize = 200;
/// Upstream `_MAX_ANCESTOR_HOPS` default in the fallback-evicted walk.
pub const MAX_ANCESTOR_HOPS: usize = 8;
/// Upstream `_compression_lineage` walk cap.
pub const LINEAGE_CAP: usize = 200;

/// Upstream `handlers(connection)` dispatch keys, in registration order.
pub const HANDLER_NAMES: [&str; 14] = [
    "session.control.read",
    "process.list",
    "subagent.list",
    "subagent.tail",
    "approval.pending",
    "approval.received",
    "process.stop",
    "process.kill",
    "reload.mcp",
    "file.attach",
    "tools.show",
    "skills.reload",
    "subagent.steer",
    "subagent.interrupt",
];

/// The observable half of upstream `AuthorityRefusal`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    InvalidParams,
    NotFound,
    PermissionDenied,
    StorageUnavailable,
    ProcessNotFound,
    StaleGeneration,
    UnsupportedProjection,
    McpServersUnavailable { detail: String },
}

impl Refusal {
    /// The upstream `reason` string (the client-facing discriminator).
    pub fn reason(&self) -> &str {
        match self {
            Self::InvalidParams => "invalid_params",
            Self::NotFound => "not_found",
            Self::PermissionDenied => "permission_denied",
            Self::StorageUnavailable => "storage_unavailable",
            Self::ProcessNotFound => "process_not_found",
            Self::StaleGeneration => "stale_generation",
            Self::UnsupportedProjection => "unsupported_projection",
            Self::McpServersUnavailable { .. } => "mcp_servers_unavailable",
        }
    }

    /// The upstream `detail`, only set by the MCP refusal.
    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::McpServersUnavailable { detail } => Some(detail),
            _ => None,
        }
    }
}

/// Upstream RPC `params`.
pub type Params = BTreeMap<String, Value>;

/// Reject unknown keys and missing/empty required strings, as every upstream
/// `AuthorityRefusal('invalid_params')` guard does. `profile` is optional.
pub fn validate_fields(
    params: &Params,
    allowed: &[&str],
    required_strings: &[&str],
) -> Result<(), Refusal> {
    if params.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(Refusal::InvalidParams);
    }
    for name in required_strings {
        if !matches!(params.get(*name), Some(Value::String(value)) if !value.is_empty()) {
            return Err(Refusal::InvalidParams);
        }
    }
    Ok(())
}

/// `ref.session_id` must be a non-empty string (it is always a string here).
pub fn validate_session_id(session_id: &str) -> Result<(), Refusal> {
    if session_id.is_empty() {
        Err(Refusal::InvalidParams)
    } else {
        Ok(())
    }
}

/// Upstream `read` field set; `tail` additionally requires `subagent_id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionKind {
    Control,
    Processes,
    Subagents,
    Tail,
}

/// Validates `read`'s params for the requested projection.
pub fn validate_read(
    kind: ProjectionKind,
    session_id: &str,
    params: &Params,
) -> Result<(), Refusal> {
    let mut allowed = vec!["session_id", "profile"];
    if kind == ProjectionKind::Tail {
        allowed.push("subagent_id");
    }
    validate_fields(params, &allowed, &[])?;
    validate_session_id(session_id)?;
    if kind == ProjectionKind::Tail
        && !matches!(params.get("subagent_id"), Some(Value::String(id)) if !id.is_empty())
    {
        return Err(Refusal::InvalidParams);
    }
    Ok(())
}

/// Validates `approval.pending` / `approval.received`.
pub fn validate_approvals(ack: bool, session_id: &str, params: &Params) -> Result<(), Refusal> {
    let mut allowed = vec!["session_id", "profile"];
    let mut required = Vec::new();
    if ack {
        allowed.push("request_id");
        required.push("request_id");
    }
    validate_fields(params, &allowed, &required)?;
    validate_session_id(session_id)
}

/// Validates `show_tools`, `reload_skills` and `stop_processes`.
pub fn validate_simple_control(session_id: &str, params: &Params) -> Result<(), Refusal> {
    validate_fields(params, &["session_id", "profile"], &[])?;
    validate_session_id(session_id)
}

/// Validates `process.kill`: a non-empty `process_id` is required.
pub fn validate_kill_process(session_id: &str, params: &Params) -> Result<(), Refusal> {
    validate_fields(
        params,
        &["session_id", "process_id", "profile"],
        &["process_id"],
    )?;
    validate_session_id(session_id)
}

/// Validates `subagent.steer` / `subagent.interrupt`; `steer` also needs `text`.
pub fn validate_subagent_control(
    steer: bool,
    session_id: &str,
    params: &Params,
) -> Result<(), Refusal> {
    let mut required = vec!["session_id", "subagent_id"];
    if steer {
        required.push("text");
    }
    validate_fields(
        params,
        &["session_id", "profile", "subagent_id", "text"],
        &required,
    )?;
    validate_session_id(session_id)
}

/// Validates `file.attach`: every value except the staged-upload receipt must
/// be a string, and a present receipt must be an object.
pub fn validate_attach(session_id: &str, params: &Params) -> Result<(), Refusal> {
    validate_fields(
        params,
        &["session_id", "profile", "path", "data_url", "name", "staged_upload"],
        &[],
    )?;
    validate_session_id(session_id)?;
    for (key, value) in params {
        if key == "staged_upload" {
            if !value.is_object() {
                return Err(Refusal::InvalidParams);
            }
        } else if !value.is_string() {
            return Err(Refusal::InvalidParams);
        }
    }
    Ok(())
}

/// Validates `reload.mcp` keys and the `session:control` capability. The
/// `confirm` value is checked by [`mcp_reload_decision`] (its absence is a
/// `confirm_required` answer, not a refusal).
pub fn validate_reload_mcp(params: &Params, has_control: bool) -> Result<(), Refusal> {
    validate_fields(params, &["session_id", "confirm", "rev", "profile"], &[])?;
    if !has_control {
        return Err(Refusal::PermissionDenied);
    }
    Ok(())
}

/// One record of the in-process subagent registry.
#[derive(Debug, Clone, PartialEq)]
pub struct SubagentRecord {
    pub subagent_id: String,
    pub parent_id: Option<String>,
    pub depth: Option<i64>,
    pub goal: Option<String>,
    pub delegation_id: Option<String>,
    pub model: Option<String>,
    pub started_at: Option<String>,
    pub status: Option<String>,
    pub tool_count: Option<u64>,
    pub last_tool: Option<String>,
    pub accepting_steer: bool,
    /// `agent.session_id`, projected as `child_session_id`.
    pub child_session_id: Option<String>,
    /// `agent._session_db` scope key, used by the lineage ownership checks.
    pub store_key: Option<String>,
    /// Durable owner id written on the record.
    pub owner_agent_session_id: Option<String>,
    /// `_live_transcript_path`, read by `subagent.tail`.
    pub transcript_path: Option<PathBuf>,
}

fn json_string(value: Option<&str>) -> Value {
    value.map_or(Value::Null, |text| json!(text))
}

fn json_number(value: Option<u64>) -> Value {
    value.map_or(Value::Null, |n| json!(n))
}

/// Upstream `subagent_row`: the eleven pinned fields plus `child_session_id`.
pub fn subagent_row(record: &SubagentRecord) -> Map<String, Value> {
    let mut row = Map::new();
    row.insert("subagent_id".into(), json_string(Some(&record.subagent_id)));
    row.insert("parent_id".into(), json_string(record.parent_id.as_deref()));
    row.insert(
        "depth".into(),
        record.depth.map_or(Value::Null, |d| json!(d)),
    );
    row.insert("goal".into(), json_string(record.goal.as_deref()));
    row.insert(
        "delegation_id".into(),
        json_string(record.delegation_id.as_deref()),
    );
    row.insert("model".into(), json_string(record.model.as_deref()));
    row.insert("started_at".into(), json_string(record.started_at.as_deref()));
    row.insert("status".into(), json_string(record.status.as_deref()));
    row.insert("tool_count".into(), json_number(record.tool_count));
    row.insert("last_tool".into(), json_string(record.last_tool.as_deref()));
    row.insert("accepting_steer".into(), json!(record.accepting_steer));
    row.insert(
        "child_session_id".into(),
        json_string(
            record
                .child_session_id
                .as_deref()
                .filter(|id| !id.is_empty()),
        ),
    );
    row
}

/// Upstream `subagent_tail` result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TailResult {
    pub subagent_id: String,
    pub available: bool,
    pub text: String,
    pub truncated: bool,
}

/// Upstream `subagent_tail`: read the last `TAIL_BYTES` of the child's live
/// transcript; a missing record, path, or unreadable file is `available: false`.
pub fn subagent_tail(records: &[SubagentRecord], subagent_id: &str) -> TailResult {
    let result = TailResult {
        subagent_id: subagent_id.to_string(),
        available: false,
        text: String::new(),
        truncated: false,
    };
    let Some(path) = records
        .iter()
        .find(|record| record.subagent_id == subagent_id)
        .and_then(|record| record.transcript_path.as_deref())
    else {
        return result;
    };
    let Ok(mut stream) = File::open(path) else {
        return result;
    };
    let Ok(size) = stream.seek(SeekFrom::End(0)) else {
        return result;
    };
    if stream.seek(SeekFrom::Start(size.saturating_sub(TAIL_BYTES))).is_err() {
        return result;
    }
    let mut buffer = Vec::new();
    if stream.take(TAIL_BYTES).read_to_end(&mut buffer).is_err() {
        return result;
    }
    TailResult {
        available: true,
        text: String::from_utf8_lossy(&buffer).into_owned(),
        truncated: size > TAIL_BYTES,
    }
}

/// One stored session row for the compression-lineage walk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    pub parent_session_id: Option<String>,
    pub compression_child: bool,
}

/// The read-only store seam upstream reads through its persistence handle.
pub trait SessionLookup {
    fn session(&self, session_id: &str) -> Option<SessionRow>;
}

/// Upstream `_compression_lineage`: the session plus the segments it continues,
/// walked backward with a cycle guard and a 200-id cap.
pub fn compression_lineage<S: SessionLookup>(store: &S, session_id: &str) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    if session_id.is_empty() {
        return ids;
    }
    let mut current = session_id.to_string();
    ids.insert(current.clone());
    while ids.len() < LINEAGE_CAP {
        let Some(row) = store.session(&current) else {
            break;
        };
        if !row.compression_child {
            break;
        }
        let Some(parent) = row.parent_session_id else {
            break;
        };
        if ids.contains(&parent) {
            break;
        }
        ids.insert(parent.clone());
        current = parent;
    }
    ids
}

/// Upstream `_ownership`: routing keys and durable owners a process must match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ownership {
    pub keys: BTreeSet<String>,
    pub owners: BTreeSet<String>,
}

/// Routing key plus the session's compression lineage, agent id and subagents;
/// `None` and empty ids are discarded upstream.
pub fn ownership<'a>(
    route: &str,
    lineage: &BTreeSet<String>,
    agent_session_id: Option<&str>,
    subagent_ids: impl IntoIterator<Item = &'a str>,
) -> Ownership {
    let mut keys = lineage.clone();
    keys.insert(route.to_string());
    let mut owners = lineage.clone();
    if let Some(id) = agent_session_id {
        owners.insert(id.to_string());
    }
    owners.extend(subagent_ids.into_iter().map(str::to_string));
    owners.retain(|id| !id.is_empty());
    Ownership { keys, owners }
}

/// One process-registry entry as `process.list` reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessEntry {
    pub id: String,
    pub command: String,
    pub exited: bool,
    pub exit_code: Option<i64>,
    pub started_at: i64,
    pub exited_at: Option<i64>,
    pub completion_reason: Option<String>,
    pub output_tail: String,
    pub session_key: String,
    pub owner_task_id: Option<String>,
    pub task_id: Option<String>,
}

fn owned_by(entry: &ProcessEntry, target: &Ownership) -> bool {
    if !target.keys.contains(&entry.session_key) {
        return false;
    }
    let owner = entry.owner_task_id.as_deref().or(entry.task_id.as_deref());
    owner.is_some_and(|id| target.owners.contains(id))
}

/// Upstream `process_snapshot`: the session's own processes with the classic
/// dock's command cap, status fields and 32k output tail.
pub fn process_snapshot(
    processes: &[ProcessEntry],
    target: &Ownership,
) -> Vec<Map<String, Value>> {
    processes
        .iter()
        .filter(|entry| owned_by(entry, target))
        .map(|entry| {
            let mut row = Map::new();
            row.insert("session_id".into(), json!(entry.id));
            row.insert(
                "command".into(),
                json!(entry.command.chars().take(COMMAND_CAP).collect::<String>()),
            );
            row.insert(
                "status".into(),
                json!(if entry.exited { "exited" } else { "running" }),
            );
            row.insert("exit_code".into(), entry.exit_code.map_or(Value::Null, |c| json!(c)));
            row.insert("started_epoch".into(), json!(entry.started_at));
            row.insert(
                "exited_at".into(),
                entry.exited_at.map_or(Value::Null, |t| json!(t)),
            );
            row.insert(
                "completion_reason".into(),
                if entry.exited {
                    json_string(entry.completion_reason.as_deref())
                } else {
                    Value::Null
                },
            );
            let tail: String = entry
                .output_tail
                .chars()
                .rev()
                .take(PROCESS_TAIL_CHARS)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            row.insert("output_tail".into(), json!(tail));
            row
        })
        .collect()
}

/// The ids a stop/kill verb may target: the same ownership rule as the list.
pub fn owned_process_ids(processes: &[ProcessEntry], target: &Ownership) -> Vec<String> {
    processes
        .iter()
        .filter(|entry| owned_by(entry, target))
        .map(|entry| entry.id.clone())
        .collect()
}

/// Upstream `_session_servers`: policy toolsets that are enabled MCP servers
/// and ready, sorted.
pub fn session_servers(
    policy_toolsets: &[String],
    enabled_mcp: &[String],
    ready: &[String],
) -> Vec<String> {
    let enabled: BTreeSet<&str> = enabled_mcp.iter().map(String::as_str).collect();
    let ready: BTreeSet<&str> = ready.iter().map(String::as_str).collect();
    let mut selected: Vec<String> = policy_toolsets
        .iter()
        .filter(|name| enabled.contains(name.as_str()) && ready.contains(name.as_str()))
        .cloned()
        .collect();
    selected.sort();
    selected.dedup();
    selected
}

/// One `(key, names)` entry of upstream's reconcile result, in insertion order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpChange<'a> {
    pub key: &'a str,
    pub names: &'a [String],
}

/// Upstream `reload.mcp` outcomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpOutcome {
    ConfirmRequired,
    PermissionDenied,
    Unavailable { detail: String },
    Reloaded(McpResult),
}

/// The success payload of `reload.mcp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpResult {
    pub message: String,
    pub loaded_rev: Option<String>,
    pub session: Option<String>,
    pub unavailable: Vec<String>,
    pub session_servers: Vec<String>,
}

/// The caller-bound context of `reload.mcp`: `rev` is the client's `rev`
/// param, `held_rev` the policy's committed revision, and `session` is
/// `_commit_session_mcp`'s answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpContext<'a> {
    pub confirm: bool,
    pub has_control: bool,
    pub rev: Option<&'a str>,
    pub held_rev: &'a str,
    pub session: Option<&'a str>,
}

/// The pure decision core of upstream `reload_mcp` (lines 330-372).
/// An `added` name that did not connect is not an applied change.
pub fn mcp_reload_decision(
    context: &McpContext<'_>,
    changes: &[McpChange<'_>],
    failed: &[String],
    servers: Vec<String>,
) -> McpOutcome {
    if !context.has_control {
        return McpOutcome::PermissionDenied;
    }
    if !context.confirm {
        return McpOutcome::ConfirmRequired;
    }
    let mut applied = Vec::new();
    for change in changes {
        let names: Vec<String> = change
            .names
            .iter()
            .filter(|name| change.key != "added" || !failed.contains(*name))
            .cloned()
            .collect();
        if !names.is_empty() {
            applied.push((change.key, names));
        }
    }
    let took_effect = applied
        .iter()
        .any(|(key, _)| *key == "removed" || *key == "added");
    if !failed.is_empty()
        && context.session != Some("applied")
        && !took_effect
        && context.rev != Some(context.held_rev)
    {
        return McpOutcome::Unavailable {
            detail: format!("did not connect: {}", failed.join(", ")),
        };
    }
    let changed = if applied.is_empty() {
        "no server changes".to_string()
    } else {
        applied
            .iter()
            .map(|(key, names)| format!("{key}: {}", names.join(", ")))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let note = match context.session {
        Some("applied") => "; this chat's tools changed for its next turn",
        Some("busy") => {
            "; this chat is busy: its new tools apply once the turn finishes and reload runs again \
             or the chat is reopened"
        }
        _ => "",
    };
    let unavailable = if failed.is_empty() {
        String::new()
    } else {
        format!("; did not connect: {}", failed.join(", "))
    };
    McpOutcome::Reloaded(McpResult {
        message: format!("MCP servers reconciled ({changed}){note}{unavailable}"),
        loaded_rev: (!context.held_rev.is_empty()).then(|| context.held_rev.to_string()),
        session: context.session.map(str::to_string),
        unavailable: failed.to_vec(),
        session_servers: servers,
    })
}

/// Lexical `..` / `.` normalization used when a path does not exist upstream
/// (`Path.resolve()` is non-strict); existing paths resolve symlinks first.
fn resolved_path(path: &Path) -> PathBuf {
    if let Ok(canonical) = path.canonicalize() {
        return canonical;
    }
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Upstream `_reachable_upload_home`: a browser pick may come from this
/// authority's own home or, for a host-scoped grant, a served sibling — never
/// another profile on disk.
pub fn reachable_upload_home(
    raw_home: Option<&str>,
    own_home: &str,
    sibling_homes: &[String],
    host_scoped: bool,
) -> bool {
    let Some(raw) = raw_home.filter(|home| !home.is_empty()) else {
        return false;
    };
    let target = resolved_path(Path::new(raw));
    let mut homes = vec![own_home.to_string()];
    if host_scoped {
        homes.extend(sibling_homes.iter().cloned());
    }
    homes
        .iter()
        .any(|home| resolved_path(Path::new(home)) == target)
}

/// An agent in the subagent ancestor chain, as the fallback-evicted walk sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AncestorAgent {
    pub parent: Option<usize>,
    pub evicted_marker: Option<String>,
    pub session_id: Option<String>,
    pub store_key: Option<String>,
    pub gateway_session_key: Option<String>,
}

fn marker_is_set(marker: Option<&str>) -> bool {
    marker.is_some_and(|value| !value.is_empty())
}

/// Upstream `_has_fallback_evicted_ancestor`, bounded by `MAX_ANCESTOR_HOPS`.
pub fn has_fallback_evicted_ancestor(
    agents: &[AncestorAgent],
    start: Option<usize>,
    target_sids: &BTreeSet<String>,
    expected_db: Option<&str>,
    route: Option<&str>,
) -> bool {
    if target_sids.is_empty() {
        return false;
    }
    let mut current = start;
    for _ in 0..MAX_ANCESTOR_HOPS {
        current = match current.and_then(|index| agents.get(index)) {
            Some(agent) => agent.parent,
            None => return false,
        };
        let Some(agent) = current.and_then(|index| agents.get(index)) else {
            return false;
        };
        let Some(marker) = agent.evicted_marker.as_deref() else {
            continue;
        };
        if !marker_is_set(Some(marker)) {
            continue;
        }
        if !agent
            .session_id
            .as_deref()
            .is_some_and(|sid| target_sids.contains(sid))
        {
            continue;
        }
        if (expected_db.is_some() || agent.store_key.is_some())
            && agent.store_key.as_deref() != expected_db
        {
            continue;
        }
        if route.is_some() && Some(marker) != route {
            continue;
        }
        if route.is_none()
            && agent
                .gateway_session_key
                .as_deref()
                .is_some_and(|key| key != marker)
        {
            continue;
        }
        return true;
    }
    false
}

/// Upstream `_owned_by_lineage`: a record owned by a session in this
/// conversation's lineage and written to the same profile's store.
pub fn owned_by_lineage(
    owner_session_id: Option<&str>,
    agent_store_key: Option<&str>,
    target_sids: &BTreeSet<String>,
    expected_db: Option<&str>,
) -> bool {
    let Some(owner) = owner_session_id else {
        return false;
    };
    if !target_sids.contains(owner) {
        return false;
    }
    expected_db.is_some() && agent_store_key == expected_db
}

/// Upstream `_below_owned`: a worker of a child the roster already owns, in
/// the same profile's store.
pub fn below_owned(
    agent_store_key: Option<&str>,
    expected_db: Option<&str>,
    ancestors: &[AncestorAgent],
    start: Option<usize>,
    owned_agents: &BTreeSet<usize>,
) -> bool {
    let Some(expected) = expected_db else {
        return false;
    };
    if agent_store_key != Some(expected) {
        return false;
    }
    let mut current = start;
    for _ in 0..MAX_ANCESTOR_HOPS {
        current = match current.and_then(|index| agents.get(index)) {
            Some(agent) => agent.parent,
            None => return false,
        };
        let Some(index) = current else {
            return false;
        };
        if owned_agents.contains(&index) {
            return true;
        }
    }
    false
}
