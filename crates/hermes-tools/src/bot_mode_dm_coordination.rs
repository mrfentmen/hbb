//! `message_agent` fan-out coordination, ported from
//! `tools/bot_mode_dm_coordination.py` (shim) → `bots/dm_coordination.py` @ a6d60ed.
//!
//! Fan-out resolves every target like a single `message_agent` call, then one
//! combined runner (`bot_mode_dm.py --fan-out <spec>`) runs those per-target
//! runners side by side and prints ONE result: a typed outcome per teammate.
//! Cancel withdraws the caller's own queued request (or stops the turn it
//! started) through the teammate owner's `prompt.cancel`; only the author may.
//!
//! The runner half (`run_fan_out`) is stdlib only upstream; here it is std +
//! `serde_json` / `regex` (both already workspace dependencies).
//!
//! DOCUMENTED DIVERGENCES:
//! - `_dispatch`, `_start_combined` (delivery spawn, dm dir, completion chars),
//!   `Sender`, and the cancel path's roster read + `_authority_rpc` live in
//!   `bots/dm_delivery.py` and `bots/live_delivery.py` (other lanes). This
//!   module owns the pure coordination logic: target splitting, destination
//!   classification, runner-output classification, outcome mapping, the
//!   fan-out join runner, the delivery-id gate, and the cancel detail table.
//! - `outcome_line` / `combined_summary` are co-located here from
//!   `bots/dm_outcome.py` (stdlib-only upstream) so the join runner prints the
//!   same lead line; the canonical home stays `bots/dm_outcome.py` when that
//!   leaf lands — keep the two in sync.
//! - Cancel errors here are `{"error": msg}`; upstream `_err` also attaches a
//!   `reason` via `bots/failure_reasons.py::classify_agent_error` (another lane).
//! - Alias expansion (`alias_forms` / `local_alias_map` over profile.yaml
//!   display names in `bots/roster_probe.py`) is the caller's job: build a
//!   [`RosterResolver`] from real roster data. The single-hit rule
//!   (ambiguous friendly name resolves to `None`) is enforced here.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{Map, Value};

/// Bound for one sub-runner inside the join (upstream `FAN_OUT_WAIT_SECONDS`).
pub const FAN_OUT_WAIT_SECONDS: u64 = 32 * 60;

/// How a sub-runner reports: the live lane (`--run-delivery query-file`)
/// prints one JSON payload; the relay waiter and `hermes peer dm` print text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunnerOutput {
    Json,
    Text,
}

impl RunnerOutput {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Text => "text",
        }
    }
}

/// `(transport, recipient)` for one target name, resolved in `_dispatch` order:
/// a peer target first, then a connection-qualified relay name, then a local bot.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Destination {
    Peer(String),
    Relay(String),
    Local(String),
    Unresolved(String),
}

impl Destination {
    /// The dedup key `split_targets` uses: same destination, one send.
    pub fn key(&self) -> (String, String) {
        match self {
            Self::Peer(r) => ("peer".to_string(), r.clone()),
            Self::Relay(r) => ("relay".to_string(), r.clone()),
            Self::Local(r) => ("local".to_string(), r.clone()),
            Self::Unresolved(r) => ("unresolved".to_string(), r.clone()),
        }
    }
}

/// Boundary to `bots/roster_probe.py`: map a target to a local profile folder id.
///
/// Real behavior: exact folder id (case-insensitive) first; otherwise the
/// alias forms of friendly names / Desktop @-slugs, with an ambiguous name
/// resolving to `None` so a DM never lands on the wrong bot. The caller that
/// owns roster data expands the alias forms; this trait only applies them.
pub trait LocalNameResolver {
    fn resolve_local_name(&self, name: &str) -> Option<String>;
}

/// Resolver built from real roster data: exact folder ids plus a precomputed
/// alias-form map (`form.lower()` → candidate folder ids).
#[derive(Debug, Clone, Default)]
pub struct RosterResolver {
    pub roster: Vec<String>,
    pub aliases: HashMap<String, Vec<String>>,
}

impl RosterResolver {
    pub fn new(roster: Vec<String>, aliases: HashMap<String, Vec<String>>) -> Self {
        Self { roster, aliases }
    }
}

impl LocalNameResolver for RosterResolver {
    fn resolve_local_name(&self, name: &str) -> Option<String> {
        let want = name.trim().to_lowercase();
        if want.is_empty() {
            return None;
        }
        if let Some(exact) = self.roster.iter().find(|n| n.to_lowercase() == want) {
            return Some(exact.clone());
        }
        match self.aliases.get(&want) {
            Some(hits) => {
                let uniq: HashSet<&String> = hits.iter().collect();
                if uniq.len() == 1 {
                    uniq.into_iter().next().cloned()
                } else {
                    None
                }
            }
            None => None,
        }
    }
}

fn strip_at_prefix(name: &str) -> &str {
    name.trim_start_matches('@')
}

fn peer_target_regex() -> Regex {
    // Mirrors `_PEER_TARGET_RE` in bots/dm_delivery.py.
    Regex::new(r"^([a-z0-9][a-z0-9_-]{0,63})/([a-zA-Z0-9][a-zA-Z0-9_-]{0,63})$")
        .expect("peer target regex is static")
}

/// `bots/dm_coordination.py::_destination`.
pub fn classify_destination(
    name: &str,
    peers: &[String],
    resolver: &impl LocalNameResolver,
    peer_re: &Regex,
) -> Destination {
    if let Some(caps) = peer_re.captures(name) {
        let key = format!(
            "{}/{}",
            caps.get(1).map(|m| m.as_str()).unwrap_or_default(),
            caps.get(2).map(|m| m.as_str()).unwrap_or_default()
        )
        .to_lowercase();
        return Destination::Peer(key);
    }
    if peers_contain(peers, &name.to_lowercase()) {
        return Destination::Peer(format!("{}/", name.to_lowercase()));
    }
    if name.contains('@') {
        return Destination::Relay(name.to_lowercase());
    }
    match resolver.resolve_local_name(name) {
        Some(local) => Destination::Local(local),
        None => Destination::Unresolved(name.to_lowercase()),
    }
}

fn peers_contain(peers: &[String], want: &str) -> bool {
    peers.iter().any(|p| p.to_lowercase() == want)
}

/// `bots/dm_coordination.py::split_targets`: the recipients one `target` names.
///
/// One name, or a comma-separated list deduplicated by destination. A friendly
/// name that itself contains a comma still resolves whole: when the whole raw
/// string names a local bot it is returned as-is.
pub fn split_targets(
    target: &str,
    peers: &[String],
    resolver: &impl LocalNameResolver,
) -> Vec<String> {
    let peer_re = peer_target_regex();
    split_targets_with(target, peers, resolver, &peer_re)
}

fn split_targets_with(
    target: &str,
    peers: &[String],
    resolver: &impl LocalNameResolver,
    peer_re: &Regex,
) -> Vec<String> {
    let raw = strip_at_prefix(target.trim());
    if !raw.contains(',') || resolver.resolve_local_name(raw).is_some() {
        return if raw.is_empty() {
            Vec::new()
        } else {
            vec![raw.to_string()]
        };
    }
    let mut seen: Vec<((String, String), String)> = Vec::new();
    for part in raw.split(',') {
        let name = strip_at_prefix(part.trim());
        if name.is_empty() {
            continue;
        }
        let key = classify_destination(name, peers, resolver, peer_re).key();
        if !seen.iter().any(|(k, _)| k == &key) {
            seen.push((key, name.to_string()));
        }
    }
    seen.into_iter().map(|(_, name)| name).collect()
}

/// Split `--run-delivery [--author <json>] <mode> <dm_file> <argv…>` into
/// `(author_json, mode, dm_file, argv)`; `None` when malformed.
/// Mirrors `_runner_argv` in `bots/dm_delivery.py`.
pub fn parse_runner_argv(args: &[String]) -> Option<(Option<String>, String, String, Vec<String>)> {
    if args.first().map(String::as_str) != Some("--run-delivery") {
        return None;
    }
    let mut rest = &args[1..];
    let mut author: Option<String> = None;
    if rest.first().map(String::as_str) == Some("--author") {
        if rest.len() < 2 {
            return None;
        }
        author = Some(rest[1].clone());
        rest = &rest[2..];
    }
    if rest.len() < 2 || (rest[0] != "stdin" && rest[0] != "query-file") {
        return None;
    }
    Some((
        author,
        rest[0].clone(),
        rest[1].clone(),
        rest[2..].to_vec(),
    ))
}

/// Minimal POSIX `shlex.split`: single/double quotes and backslash escapes.
/// `Err` on an unclosed quote (upstream `ValueError`, treated as failed start).
pub fn split_command(command: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut quote: Option<char> = None;
    let mut chars = command.chars().peekable();
    while let Some(ch) = chars.next() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else if q == '"' && ch == '\\' {
                    match chars.next() {
                        Some(esc) => cur.push(esc),
                        None => cur.push('\\'),
                    }
                } else {
                    cur.push(ch);
                }
            }
            None => match ch {
                '\'' | '"' => {
                    quote = Some(ch);
                    in_word = true;
                }
                '\\' => match chars.next() {
                    Some(esc) => {
                        cur.push(esc);
                        in_word = true;
                    }
                    None => {
                        cur.push('\\');
                        in_word = true;
                    }
                },
                c if c.is_whitespace() => {
                    if in_word {
                        out.push(std::mem::take(&mut cur));
                        in_word = false;
                    }
                }
                _ => {
                    cur.push(ch);
                    in_word = true;
                }
            },
        }
    }
    if quote.is_some() {
        return Err("unclosed quote in command".to_string());
    }
    if in_word {
        out.push(cur);
    }
    Ok(out)
}

/// How a sub-runner reports for a delivery `command`.
/// Mirrors `_runner_output`: `json` only when the command runs the live lane.
pub fn runner_output_kind(command: &str) -> RunnerOutput {
    let argv = split_command(command).unwrap_or_default();
    let marker = argv
        .iter()
        .position(|a| a == "--run-delivery")
        .unwrap_or(argv.len());
    match parse_runner_argv(&argv[marker..]) {
        Some((_, mode, _, _)) if mode == "query-file" => RunnerOutput::Json,
        _ => RunnerOutput::Text,
    }
}

/// A sub-runner's typed outcome, as a JSON object minus `to`/`delivery_id`.
/// Mirrors `_outcome`. Only a `json` runner's stdout is a delivery record; a
/// `text` runner's successful stdout is the teammate's answer verbatim (even
/// one that looks like JSON).
pub fn outcome_for(output: RunnerOutput, returncode: i32, stdout: &str, stderr: &str) -> Value {
    let text = stdout.trim();
    if output == RunnerOutput::Json || returncode != 0 {
        let last_line = if text.is_empty() {
            None
        } else {
            text.split('\n').next_back()
        };
        let parsed: Option<Value> = last_line.and_then(|line| serde_json::from_str(line).ok());
        if let Some(Value::Object(mut map)) = parsed {
            map.remove("delivery_id");
            let has_error = map
                .get("error")
                .is_some_and(|v| !v.is_null() && v != &Value::String(String::new()));
            map.entry("status".to_string()).or_insert(Value::String(
                if has_error { "failed" } else { "settled" }.to_string(),
            ));
            return Value::Object(map);
        }
    }
    if returncode == 0 {
        let mut map = Map::new();
        map.insert("status".to_string(), Value::from("settled"));
        map.insert(
            "reply".to_string(),
            Value::from(if text.is_empty() {
                "(empty reply)".to_string()
            } else {
                text.to_string()
            }),
        );
        return Value::Object(map);
    }
    let said = [text, stderr.trim()]
        .iter()
        .filter(|p| !p.is_empty())
        .map(|p| p.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let mut map = Map::new();
    if said.to_lowercase().contains("do not resend") {
        map.insert("status".to_string(), Value::from("pending"));
        map.insert("detail".to_string(), Value::from(said));
    } else {
        map.insert("status".to_string(), Value::from("failed"));
        map.insert(
            "error".to_string(),
            Value::from(if said.is_empty() {
                format!("delivery runner exited {returncode}")
            } else {
                said
            }),
        );
    }
    Value::Object(map)
}

/// One sentence for one request's final record.
/// Co-located from `bots/dm_outcome.py::outcome_line` (see module docs).
pub fn outcome_line(to: &str, entry: &Value) -> String {
    let status = entry.get("status").and_then(Value::as_str).unwrap_or("");
    if status == "settled" {
        let replied = entry
            .get("reply")
            .is_some_and(|v| !v.is_null() && v != &Value::String(String::new()));
        return if replied {
            format!("{to} answered.")
        } else {
            format!("{to} finished its turn without replying.")
        };
    }
    let why = entry
        .get("error")
        .or_else(|| entry.get("detail"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .trim_end_matches('.')
        .to_string();
    if status == "cancelled" {
        return format!("{to} never answered: the request was cancelled.");
    }
    if matches!(status, "queued" | "claimed" | "pending") {
        let state = entry
            .get("target_state")
            .and_then(Value::as_str)
            .unwrap_or("");
        let where_ = match state {
            "unreachable" => "its gateway is not reachable",
            "waiting_approval" => "it is waiting for its own user to approve a command",
            "waiting_clarify" => "it is waiting for its own user to answer a question",
            "paused" => "it is not starting new turns (restarting or updating)",
            "working" => "its turn is still running",
            _ => "it has not finished",
        };
        return format!(
            "{to} never answered within the wait: {where_}. The request is still on their side and its \
             answer will NOT wake you; tell your user, do not resend."
        );
    }
    if status == "ambiguous" {
        return format!(
            "{to} never answered: whether it received the request is unknown ({why}). It may still run \
             once their gateway is back; do not resend."
        );
    }
    let safe = why.contains("NOT sent") || why.contains("safe to resend");
    format!(
        "{to} never answered: {}. {}",
        if why.is_empty() {
            "the delivery failed".to_string()
        } else {
            why
        },
        if safe {
            "Nothing reached them; you may resend."
        } else {
            "Do not resend blindly."
        }
    )
}

/// The fan-out join's lead line: every teammate's sentence, answered first.
/// Co-located from `bots/dm_outcome.py::combined_summary`.
pub fn combined_summary(entries: &[Value]) -> String {
    let mut lines: Vec<String> = entries
        .iter()
        .map(|e| {
            let to = e
                .get("to")
                .and_then(Value::as_str)
                .unwrap_or("a teammate");
            outcome_line(to, e)
        })
        .collect();
    lines.sort_by_key(|line| line.contains(" never answered"));
    lines.join(" ")
}

/// One fan-out spec entry: the per-target runner command.
#[derive(Debug, Clone)]
pub struct FanOutEntry {
    pub command: String,
    pub label: String,
    pub delivery_id: String,
    pub output: RunnerOutput,
}

/// Strip a UTF-8 BOM, mirroring `open(..., encoding="utf-8-sig")`.
fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{FEFF}').unwrap_or(text)
}

/// Parse and consume a fan-out spec file; the file is unlinked like upstream.
fn take_spec_entries(spec_path: &Path) -> Result<Vec<FanOutEntry>, String> {
    let raw = std::fs::read_to_string(spec_path)
        .map_err(|e| format!("cannot read fan-out spec: {e}"))?;
    let text = strip_bom(&raw);
    let entries: Vec<Value> =
        serde_json::from_str(text).map_err(|e| format!("invalid fan-out spec: {e}"))?;
    let _ = std::fs::remove_file(spec_path);
    Ok(entries
        .into_iter()
        .map(|e| {
            let output = match e.get("output").and_then(Value::as_str) {
                Some("json") => RunnerOutput::Json,
                _ => RunnerOutput::Text,
            };
            FanOutEntry {
                command: e
                    .get("command")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                label: e
                    .get("label")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                delivery_id: e
                    .get("delivery_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                output,
            }
        })
        .collect())
}

fn run_entry(entry: FanOutEntry, wait: Duration) -> Value {
    let mut map = Map::new();
    map.insert("to".to_string(), Value::from(entry.label.clone()));
    map.insert(
        "delivery_id".to_string(),
        Value::from(entry.delivery_id.clone()),
    );
    let argv = match split_command(&entry.command) {
        Ok(argv) if !argv.is_empty() => argv,
        _ => {
            map.insert("status".to_string(), Value::from("failed"));
            map.insert(
                "error".to_string(),
                Value::from("Its delivery runner could not start: invalid command"),
            );
            return Value::Object(map);
        }
    };
    let mut child = match std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => {
            map.insert("status".to_string(), Value::from("failed"));
            map.insert(
                "error".to_string(),
                Value::from(format!("Its delivery runner could not start: {e}")),
            );
            return Value::Object(map);
        }
    };
    let deadline = Instant::now() + wait;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    map.insert("status".to_string(), Value::from("pending"));
                    map.insert(
                        "detail".to_string(),
                        Value::from("No outcome within the bound. Do not resend."),
                    );
                    return Value::Object(map);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                map.insert("status".to_string(), Value::from("failed"));
                map.insert(
                    "error".to_string(),
                    Value::from(format!("Its delivery runner could not start: {e}")),
                );
                return Value::Object(map);
            }
        }
    }
    let output = match child.wait_with_output() {
        Ok(output) => output,
        Err(e) => {
            map.insert("status".to_string(), Value::from("failed"));
            map.insert(
                "error".to_string(),
                Value::from(format!("Its delivery runner could not start: {e}")),
            );
            return Value::Object(map);
        }
    };
    let outcome = outcome_for(
        entry.output,
        output.status.code().unwrap_or(1),
        &String::from_utf8_lossy(&output.stdout),
        &String::from_utf8_lossy(&output.stderr),
    );
    if let Value::Object(extra) = outcome {
        for (k, v) in extra {
            map.insert(k, v);
        }
    }
    Value::Object(map)
}

/// Runner entry: run each target's runner concurrently, print one JSON outcome
/// list. Returns 0 when every entry settled, 1 otherwise.
/// Mirrors `run_fan_out` (wait bound: [`FAN_OUT_WAIT_SECONDS`]).
pub fn run_fan_out(spec_path: &Path) -> i32 {
    run_fan_out_with_timeout(spec_path, Duration::from_secs(FAN_OUT_WAIT_SECONDS))
}

/// [`run_fan_out`] with an explicit bound (parity tests use a short bound).
pub fn run_fan_out_with_timeout(spec_path: &Path, wait: Duration) -> i32 {
    let entries = take_spec_entries(spec_path).unwrap_or_default();
    let mut handles = Vec::with_capacity(entries.len());
    for entry in entries {
        handles.push(std::thread::spawn(move || run_entry(entry, wait)));
    }
    let mut results: Vec<Value> = handles
        .into_iter()
        .map(|h| {
            h.join().unwrap_or_else(|_| {
                let mut map = Map::new();
                map.insert("status".to_string(), Value::from("failed"));
                map.insert(
                    "error".to_string(),
                    Value::from("Its delivery runner could not start: join failed"),
                );
                Value::Object(map)
            })
        })
        .collect();
    let settled = results
        .iter()
        .filter(|r| r.get("status").and_then(Value::as_str) == Some("settled"))
        .count();
    let summary = combined_summary(&results);
    for r in &mut results {
        if let Value::Object(map) = r {
            map.remove("outcome");
        }
    }
    let report = serde_json::json!({
        "outcome": summary,
        "replies": results,
        "settled": settled,
        "of": results.len(),
    });
    let _ = std::io::stdout().write_all(report.to_string().as_bytes());
    let _ = std::io::stdout().write_all(b"\n");
    if settled == results.len() { 0 } else { 1 }
}

/// Cancel takes the `delivery_id` from the sender's own `message_agent` ack:
/// a 32–64 char lowercase hex id. Mirrors the `cancel_own_delivery` gate.
pub fn is_cancelable_delivery_id(delivery_id: &str) -> bool {
    let len = delivery_id.len();
    (32..=64).contains(&len)
        && delivery_id
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The cancel detail table: what the owner's terminal receipt reported.
pub fn cancel_detail_for_status(status: &str) -> &'static str {
    match status {
        "cancelled" => "Withdrawn before it ran (or before its automatic retry); it will not run.",
        "stopping" => "Its turn was running and was told to stop; its delivery process reports how it ended.",
        _ => "That request already finished; nothing to cancel.",
    }
}

/// Cancel refusal / failure payload. Upstream `_err` also attaches a `reason`
/// from `bots/failure_reasons.py` (another lane); see module docs.
pub fn cancel_error(message: &str) -> String {
    serde_json::json!({"error": message}).to_string()
}
