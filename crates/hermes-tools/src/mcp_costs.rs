//! Declared per-tool MCP costs and the per-chat spend tally behind the budget gate.
//!
//! PARITY: `tools/mcp/costs.py` @ a6d60ed (247 LOC, ported 1:1).
//!
//! A server may declare what its tools spend (`tool_costs` in config.yaml,
//! `costs` in a portable package) and a `spend_limit` per chat. The approval
//! prompt names the cost and the chat's running total, and a call that would
//! take the chat past the limit needs an explicit yes even on a `trust: full`
//! server. Figures are the server's own declared estimates: Hermes counts the
//! declared figure (the top of a range) for every call it dispatched, never a
//! vendor's bill. Undeclared and zero-cost tools never reach any of this, so a
//! server without a table behaves exactly as before.
//!
//! PORT SEAMS (documented, invisible to upstream tests):
//! - Python `Any` config values arrive as `serde_json::Value` (the config
//!   loader's JSON mapping). `None` (missing or explicit null at the top
//!   level) behaves like upstream `config.get` yielding `None`; an explicit
//!   JSON null for a cost `note` still errors, matching
//!   `value.get("note", "")` yielding `None` upstream.
//! - `policy_key` (a bare server name, or a `(scope, name)` tuple under a
//!   multiplexer) is `PolicyKey::Bare` / `PolicyKey::Scoped`. `_live` is
//!   `live_with`, computed from the stored `unscoped_moved_to` scope.
//! - Upstream policies live in `tools.mcp.common._core._server_cost_policies`
//!   (another lane); this module keeps its own `SERVER_COST_POLICIES` table
//!   behind `set_server_cost_policy` so `pending_charge` observes the same
//!   contract. Registration call sites move here when that lane lands.
//! - `_run_key` (`ContextVar`) is a thread-local: a cron run with no chat
//!   binds its own id so each run gets its own tally.
//! - `bind_run` returns the previous value (the upstream `Token` equivalent);
//!   `unbind_run` restores it.
//! - The `asking()` context manager is `AskGuard`: one budget-prompt slot per
//!   tally, held while asking and booking so parallel calls serialize.
//! - Upstream `ValueError` surfaces as `Err(String)` with the message text
//!   verbatim (including `MCP server '...'` prefixes and Python `repr`
//!   rendering of offending values: `None`/`True`/`False`, single-quoted
//!   strings, `[...]`/`{...}` collections).
//! - Float formatting matches upstream exactly: integer amounts render with
//!   thousands separators (`1,000`); non-integers render with up to two
//!   decimals, trailing zeros (then a bare dot) stripped (`5.50` -> `5.5`);
//!   a unit ending in `s` loses it for exactly one (`1 credit`).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use once_cell::sync::Lazy;
use parking_lot::{ArcMutexGuard, Mutex, RawMutex};
use serde_json::Value;

/// Default unit when a server declares costs without naming one.
pub const DEFAULT_UNIT: &str = "credits";

/// Native `mcp_servers.<name>` keys; a portable package's `costs` maps to
/// `tool_costs`.
pub const CONFIG_KEYS: &[&str] = &["tool_costs", "spend_limit", "cost_unit"];

/// One declared tool cost: the estimate range plus an optional note.
///
/// Hermes counts the top of the range (`high`) for every dispatched call.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCost {
    pub low: f64,
    pub high: f64,
    pub note: String,
}

/// One server's validated declaration: per-tool costs, the per-chat limit
/// (`0` = no limit), and the display unit.
#[derive(Debug, Clone, PartialEq)]
pub struct CostPolicy {
    pub costs: HashMap<String, ToolCost>,
    pub limit: f64,
    pub unit: String,
}

/// Policy-table key: a bare server name, or a `(scope, name)` pair under a
/// profile multiplexer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PolicyKey {
    Bare(String),
    Scoped(String, String),
}

/// One costed call about to be admitted: what it costs and whose tally it
/// lands on. `key` is `(policy_key, approval session key)`.
#[derive(Debug, Clone)]
pub struct Charge {
    pub key: (PolicyKey, String),
    pub server: String,
    pub tool: String,
    pub cost: ToolCost,
    pub policy: CostPolicy,
}

/// Held budget-prompt slot for one tally. Acquired via `Charge::asking` and
/// released on drop; parallel calls for the same tally serialize.
pub struct AskGuard {
    _held: ArcMutexGuard<RawMutex, ()>,
}

#[derive(Debug, Default)]
struct CostState {
    spent: HashMap<(PolicyKey, String), f64>,
    ask_locks: HashMap<(PolicyKey, String), Arc<Mutex<()>>>,
    unscoped_moved_to: Option<String>,
}

static STATE: Lazy<Mutex<CostState>> = Lazy::new(|| Mutex::new(CostState::default()));

static SERVER_COST_POLICIES: Lazy<Mutex<HashMap<PolicyKey, CostPolicy>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

thread_local! {
    static RUN_KEY: RefCell<String> = RefCell::new(String::new());
}

/// Resolve a tally key through the multiplexing move, if one happened.
fn live_with(scope: &Option<String>, key: &(PolicyKey, String)) -> (PolicyKey, String) {
    match (&key.0, scope) {
        (PolicyKey::Bare(name), Some(moved)) => (
            PolicyKey::Scoped(moved.clone(), name.clone()),
            key.1.clone(),
        ),
        _ => key.clone(),
    }
}

/// Python `str.__repr__` quote-selection + common escapes.
fn py_repr_str(s: &str) -> String {
    let has_single = s.contains('\'');
    let has_double = s.contains('"');
    let use_double = has_single && !has_double;
    let mut out = String::with_capacity(s.len() + 2);
    out.push(if use_double { '"' } else { '\'' });
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '"' if use_double => out.push_str("\\\""),
            '\'' if !use_double => out.push_str("\\'"),
            other => out.push(other),
        }
    }
    out.push(if use_double { '"' } else { '\'' });
    out
}

/// Python `repr` for the JSON values a config can carry (`None`/`True`/
/// `False`, numbers verbatim, single-quoted strings and collections).
fn py_repr_value(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => py_repr_str(s),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(py_repr_value).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(map) => {
            let parts: Vec<String> = map
                .iter()
                .map(|(k, v)| format!("{}: {}", py_repr_str(k), py_repr_value(v)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

/// Insert thousands separators into a bare integer rendering.
fn comma_group(int_part: &str) -> String {
    let (negative, digits) = match int_part.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, int_part),
    };
    let mut reversed = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            reversed.push(',');
        }
        reversed.push(c);
    }
    let mut grouped: String = reversed.chars().rev().collect();
    if negative {
        grouped.insert(0, '-');
    }
    grouped
}

/// Upstream `_fmt`: integers with separators, others with up to two
/// decimals and trailing zeros (then a bare dot) stripped.
fn fmt_amount(amount: f64) -> String {
    if amount.fract() == 0.0 {
        comma_group(&format!("{:.0}", amount))
    } else {
        let rendered = format!("{:.2}", amount);
        let (int_part, frac_part) = rendered.split_once('.').unwrap_or((rendered.as_str(), "00"));
        let mut out = format!("{}.{}", comma_group(int_part), frac_part);
        while out.ends_with('0') {
            out.pop();
        }
        if out.ends_with('.') {
            out.pop();
        }
        out
    }
}

/// Upstream `_qty`: `1 credit`, `5 credits` (a plural label loses its `s`
/// for exactly one).
fn qty_amount(amount: f64, unit: &str) -> String {
    let label = if amount.to_bits() == 1.0_f64.to_bits() && unit.ends_with('s') {
        &unit[..unit.len() - 1]
    } else {
        unit
    };
    format!("{} {}", fmt_amount(amount), label)
}

fn parse_number(value: &Value, where_: &str) -> Result<f64, String> {
    let bad = || format!("{where_} must be a non-negative number, not {}", py_repr_value(value));
    match value {
        Value::Bool(_) => Err(bad()),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                if i < 0 {
                    Err(bad())
                } else {
                    Ok(i as f64)
                }
            } else if let Some(u) = n.as_u64() {
                Ok(u as f64)
            } else if let Some(f) = n.as_f64() {
                if !f.is_finite() || f < 0.0 {
                    Err(bad())
                } else if f == 0.0 {
                    Ok(0.0)
                } else {
                    Ok(f)
                }
            } else {
                Err(bad())
            }
        }
        _ => Err(bad()),
    }
}

fn parse_cost(value: &Value, where_: &str) -> Result<ToolCost, String> {
    let mut note = String::new();
    let mut credits: &Value = value;
    if let Value::Object(map) = value {
        if !map.contains_key("credits") || map.keys().any(|k| k != "credits" && k != "note") {
            return Err(format!(
                "{where_} must be a number, [min, max], or {{\"credits\": ..., \"note\": \"...\"}}"
            ));
        }
        match map.get("note") {
            None => {}
            Some(Value::String(s)) => note = s.clone(),
            Some(_) => return Err(format!("{where_} note must be a string")),
        }
        if let Some(v) = map.get("credits") {
            credits = v;
        }
    }
    if let Value::Array(items) = credits {
        if items.len() != 2 {
            return Err(format!("{where_} range must be [min, max]"));
        }
        let low = parse_number(&items[0], where_)?;
        let high = parse_number(&items[1], where_)?;
        if low > high {
            return Err(format!("{where_} range must be [min, max] with min <= max"));
        }
        Ok(ToolCost {
            low,
            high,
            note: note.trim().to_string(),
        })
    } else {
        let amount = parse_number(credits, where_)?;
        Ok(ToolCost {
            low: amount,
            high: amount,
            note: note.trim().to_string(),
        })
    }
}

/// Validate one server's declaration. `None` when it declares no tool cost
/// (a limit alone has nothing to count); raises (as `Err`) naming the bad
/// key otherwise, never a silent pass.
pub fn parse_cost_policy(
    costs: Option<&Value>,
    spend_limit: Option<&Value>,
    cost_unit: Option<&Value>,
    where_: &str,
) -> Result<Option<CostPolicy>, String> {
    let mut table: HashMap<String, ToolCost> = HashMap::new();
    if let Some(v) = costs {
        if v.is_null() {
            // Explicit null reads like an absent table (`config.get` -> None).
        } else if let Value::Object(map) = v {
            for (tool, cost_value) in map {
                if tool.is_empty() {
                    return Err(format!("{where_} costs keys must be non-empty MCP tool names"));
                }
                let cost = parse_cost(cost_value, &format!("{where_} cost of '{tool}'"))?;
                table.insert(tool.clone(), cost);
            }
        } else {
            return Err(format!(
                "{where_} costs must be an object mapping MCP tool names to costs"
            ));
        }
    }
    let limit = match spend_limit {
        None => 0.0,
        Some(v) => {
            if v.is_null() {
                0.0
            } else {
                parse_number(v, &format!("{where_} spend_limit"))?
            }
        }
    };
    let unit = match cost_unit {
        None => DEFAULT_UNIT.to_string(),
        Some(v) => {
            if v.is_null() {
                DEFAULT_UNIT.to_string()
            } else if let Value::String(s) = v {
                if s.trim().is_empty() || s.chars().count() > 32 {
                    return Err(format!(
                        "{where_} cost_unit must be a short non-empty label, not {}",
                        py_repr_value(v)
                    ));
                }
                s.trim().to_string()
            } else {
                return Err(format!(
                    "{where_} cost_unit must be a short non-empty label, not {}",
                    py_repr_value(v)
                ));
            }
        }
    };
    if !table.values().any(|c| c.high > 0.0) {
        return Ok(None);
    }
    Ok(Some(CostPolicy {
        costs: table,
        limit,
        unit,
    }))
}

/// Policy of a native/translated `mcp_servers` entry (raises on malformed).
pub fn config_cost_policy(
    server_name: &str,
    config: Option<&Value>,
) -> Result<Option<CostPolicy>, String> {
    let empty = Value::Object(Default::default());
    let cfg = config.unwrap_or(&empty);
    let (tool_costs, spend_limit, cost_unit) = match cfg {
        Value::Object(map) => (
            map.get("tool_costs"),
            map.get("spend_limit"),
            map.get("cost_unit"),
        ),
        _ => (None, None, None),
    };
    parse_cost_policy(
        tool_costs,
        spend_limit,
        cost_unit,
        &format!("MCP server '{server_name}'"),
    )
}

fn add_to(spent: &mut HashMap<(PolicyKey, String), f64>, key: &(PolicyKey, String), amount: f64) {
    let entry = spent.entry(key.clone()).or_insert(0.0);
    let next = (*entry + amount).max(0.0);
    *entry = if next == 0.0 { 0.0 } else { next };
}

impl Charge {
    /// Current tally for this charge's (live) key.
    pub fn spent(&self) -> f64 {
        let state = STATE.lock();
        let live = live_with(&state.unscoped_moved_to, &self.key);
        state.spent.get(&live).copied().unwrap_or(0.0)
    }

    /// True when booking this charge would take a limited chat past its cap.
    pub fn over_limit(&self, spent: f64) -> bool {
        self.policy.limit > 0.0 && spent + self.cost.high > self.policy.limit
    }

    /// Book the estimate when it keeps the chat within its limit.
    /// Returns `(booked, spent_before)`; check and book share the lock so
    /// parallel calls cannot both slip under the limit.
    pub fn reserve_within_limit(&self) -> (bool, f64) {
        let mut state = STATE.lock();
        let live = live_with(&state.unscoped_moved_to, &self.key);
        let spent = state.spent.get(&live).copied().unwrap_or(0.0);
        if self.over_limit(spent) {
            (false, spent)
        } else {
            add_to(&mut state.spent, &live, self.cost.high);
            (true, spent)
        }
    }

    /// Book the declared figure (the top of a range).
    pub fn book(&self) {
        let mut state = STATE.lock();
        let live = live_with(&state.unscoped_moved_to, &self.key);
        add_to(&mut state.spent, &live, self.cost.high);
    }

    /// Refund a booking (a declined call adds nothing); floors at zero.
    pub fn refund(&self) {
        let mut state = STATE.lock();
        let live = live_with(&state.unscoped_moved_to, &self.key);
        add_to(&mut state.spent, &live, -self.cost.high);
    }

    /// Hold this chat's budget-prompt slot while asking and booking.
    pub fn asking(&self) -> AskGuard {
        let slot = {
            let mut state = STATE.lock();
            let live = live_with(&state.unscoped_moved_to, &self.key);
            state
                .ask_locks
                .entry(live)
                .or_insert_with(|| Arc::new(Mutex::new(())))
                .clone()
        };
        let held = Mutex::lock_arc(&slot);
        AskGuard { _held: held }
    }

    /// `Costs about 40 credits.` / `Costs 5-20 credits (per item).`
    pub fn cost_sentence(&self) -> String {
        let text = if self.cost.low.to_bits() == self.cost.high.to_bits() {
            format!("Costs about {}", qty_amount(self.cost.high, &self.policy.unit))
        } else {
            format!(
                "Costs {}-{}",
                fmt_amount(self.cost.low),
                qty_amount(self.cost.high, &self.policy.unit)
            )
        };
        if self.cost.note.is_empty() {
            format!("{text}.")
        } else {
            format!("{text} ({}).", self.cost.note)
        }
    }

    /// Running-total sentence, or the limit statement before any spend, or
    /// empty when the chat spent nothing under no limit.
    pub fn spend_sentence(&self, spent: f64) -> String {
        if spent > 0.0 {
            let mut out = format!(
                "This chat has used about {} on '{}'",
                qty_amount(spent, &self.policy.unit),
                self.server
            );
            if self.policy.limit > 0.0 {
                out.push_str(&format!(" (limit {})", fmt_amount(self.policy.limit)));
            }
            out.push('.');
            out
        } else if self.policy.limit > 0.0 {
            format!(
                "Spend limit for this chat on '{}': {}.",
                self.server,
                qty_amount(self.policy.limit, &self.policy.unit)
            )
        } else {
            String::new()
        }
    }

    /// Prompt lines: the cost sentence plus the spend sentence when non-empty.
    pub fn lines(&self, spent: f64) -> Vec<String> {
        [self.cost_sentence(), self.spend_sentence(spent)]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect()
    }

    /// Refusal text when a past-the-limit call gets no approval.
    pub fn refusal(&self, spent: f64) -> String {
        format!(
            "MCP tool '{}' on server '{}' was NOT run: this chat has used about {} on '{}' and its spend limit is {}. This call (about {}) needed an explicit approval and did not get one. Do not retry; tell the user the spend limit was reached.",
            self.tool,
            self.server,
            qty_amount(spent, &self.policy.unit),
            self.server,
            qty_amount(self.policy.limit, &self.policy.unit),
            qty_amount(self.cost.high, &self.policy.unit),
        )
    }
}

/// The charge a call to `tool_name` would add, or `None` for an
/// undeclared/zero-cost tool.
pub fn pending_charge(
    policy_key: PolicyKey,
    server_name: &str,
    tool_name: &str,
    session_key: &str,
) -> Option<Charge> {
    let policy = SERVER_COST_POLICIES.lock().get(&policy_key).cloned()?;
    let cost = policy.costs.get(tool_name)?;
    if cost.high <= 0.0 {
        return None;
    }
    let effective = RUN_KEY.with(|cell| {
        let current = cell.borrow();
        if current.is_empty() {
            session_key.to_string()
        } else {
            current.clone()
        }
    });
    Some(Charge {
        key: (policy_key, effective),
        server: server_name.to_string(),
        tool: tool_name.to_string(),
        cost: cost.clone(),
        policy,
    })
}

/// Declared tool names the server does not offer: a typo, or Hermes'
/// `mcp_<server>_` display prefix copied into the table. Those tools would
/// run with no cost and no budget, so registration warns.
pub fn unknown_cost_keys(
    policy: Option<&CostPolicy>,
    tool_names: &[String],
) -> Vec<String> {
    let Some(policy) = policy else {
        return Vec::new();
    };
    if tool_names.is_empty() {
        return Vec::new();
    }
    let offered: HashSet<&str> = tool_names.iter().map(String::as_str).collect();
    let mut unknown: Vec<String> = policy
        .costs
        .keys()
        .filter(|k| !offered.contains(k.as_str()))
        .cloned()
        .collect();
    unknown.sort();
    unknown
}

/// The chat continues under a new session id (compression rotation,
/// `/branch`): its totals move with it, or the rotation would hand a chat
/// that already spent its limit a fresh budget.
pub fn transfer_session(old_key: &str, new_key: &str) {
    if old_key.is_empty() || new_key.is_empty() || old_key == new_key {
        return;
    }
    let mut state = STATE.lock();
    let affected: Vec<(PolicyKey, String)> = state
        .spent
        .keys()
        .filter(|(_, session)| session.as_str() == old_key)
        .cloned()
        .collect();
    for key in affected {
        if let Some(amount) = state.spent.remove(&key) {
            let moved = (key.0.clone(), new_key.to_string());
            *state.spent.entry(moved).or_insert(0.0) += amount;
        }
    }
}

/// Follow `tools.mcp.scope.rekey_unscoped_connections`: a process that
/// starts multiplexing moves its bare-name policies under `(scope, name)`,
/// and the chats' totals move with them. A charge built before the move
/// (booked or refunded after it) resolves to the moved key too.
pub fn rekey_unscoped(scope: &str) {
    let mut state = STATE.lock();
    state.unscoped_moved_to = Some(scope.to_string());
    let scope_owned = scope.to_string();
    let bare_spent: Vec<((PolicyKey, String), f64)> = state
        .spent
        .iter()
        .filter(|(k, _)| matches!(k.0, PolicyKey::Bare(_)))
        .map(|(k, v)| (k.clone(), *v))
        .collect();
    for (key, amount) in bare_spent {
        if let PolicyKey::Bare(name) = &key.0 {
            state.spent.remove(&key);
            let live = (
                PolicyKey::Scoped(scope_owned.clone(), name.clone()),
                key.1.clone(),
            );
            *state.spent.entry(live).or_insert(0.0) += amount;
        }
    }
    let bare_locks: Vec<(PolicyKey, String)> = state
        .ask_locks
        .keys()
        .filter(|k| matches!(k.0, PolicyKey::Bare(_)))
        .cloned()
        .collect();
    for key in bare_locks {
        if let PolicyKey::Bare(name) = &key.0 {
            if let Some(slot) = state.ask_locks.remove(&key) {
                let live = (
                    PolicyKey::Scoped(scope_owned.clone(), name.clone()),
                    key.1.clone(),
                );
                state.ask_locks.entry(live).or_insert(slot);
            }
        }
    }
}

/// Bind a cron run's own tally key (a cron run has no chat: its approval
/// session key is `""` for every job). Returns the previous value.
pub fn bind_run(run_id: &str) -> String {
    RUN_KEY.with(|cell| cell.replace(run_id.to_string()))
}

/// Restore the run key saved by `bind_run`.
pub fn unbind_run(token: String) {
    RUN_KEY.with(|cell| {
        *cell.borrow_mut() = token;
    });
}

/// Register one server's cost policy (seam for the unported
/// `tools.mcp.common._core._server_cost_policies` table).
pub fn set_server_cost_policy(key: PolicyKey, policy: CostPolicy) {
    SERVER_COST_POLICIES.lock().insert(key, policy);
}

/// Clear tallies, prompt slots, policies, the multiplexing move, and the
/// run key. Test seam only: upstream tests patch the module globals.
pub fn reset_for_tests() {
    {
        let mut state = STATE.lock();
        state.spent.clear();
        state.ask_locks.clear();
        state.unscoped_moved_to = None;
    }
    SERVER_COST_POLICIES.lock().clear();
    RUN_KEY.with(|cell| cell.borrow_mut().clear());
}
