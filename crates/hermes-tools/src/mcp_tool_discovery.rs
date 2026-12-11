//! MCP tool discovery policy, ported from `tools/mcp/discovery.py` @ a6d60ed.
//!
//! Upstream file `tools/mcp_tool_discovery.py` (34 LOC) is a shim: it only
//! re-exports `tools.mcp.discovery`. The real behavior lives in
//! `tools/mcp/discovery.py` (974 LOC) and this module ports its
//! process-independent policy so the registry can share one decision table.
//!
//! Ported (pure, no runtime): discovery concurrency resolution
//! (`_discovery_connect_concurrency`), the geometric connect-retry backoff
//! (`_record_connect_failure` / `_clear_connect_failure` /
//! `_connect_cooldown_active`), boolish config parsing (`_parse_boolish`,
//! `mcp_server_enabled`, `_resolve_server_lazy`), transport inference
//! (`"url" in config`), the per-server status ladder in `get_mcp_status`,
//! the parallel-safe lookup (`is_mcp_tool_parallel_safe`), the
//! `supports_parallel_tool_calls` opt-in flag, the per-server candidate
//! predicate behind `_select_new_servers`, and the discovery-pass timeout
//! budget in `_run_discovery_pass`.
//!
//! Deferred (needs another lane's runtime): async connect / lazy start /
//! recycled-stdio wake-up (`_connect_server`, `_discover_and_register_server`,
//! `_discover_all`, `_ensure_lazy_server_connected`), the owner secret-scope
//! binding (`agent.secret_scope`), the MCP background loop (`tools.mcp.loop`),
//! live registration / deregistration (`tools.mcp.registration`), the schema
//! cache (`tools.mcp.schema_cache`), shutdown and orphan re-adoption
//! (`tools.mcp.lifecycle`), and status fields that only exist on a live
//! `MCPServerTask` (sampling metrics, live tool counts).

use std::collections::HashSet;

/// Default `mcp.discovery_concurrency` when config is absent or unusable.
pub const DISCOVERY_CONNECT_CONCURRENCY_DEFAULT: usize = 4;
/// Base backoff after the first failed connect, in seconds.
pub const CONNECT_RETRY_BASE_BACKOFF_SECS: f64 = 30.0;
/// Retry backoff never exceeds this, in seconds.
pub const CONNECT_RETRY_MAX_BACKOFF_SECS: f64 = 600.0;
/// One discovery wave budget, in seconds.
pub const DISCOVERY_PASS_WAVE_SECS: u64 = 120;
/// Whole-pass ceiling, in seconds (`_MCP_DISCOVERY_PASS_MAX_SEC`).
pub const DISCOVERY_PASS_MAX_SECS: u64 = 300;
/// Registry prefix for MCP tools (`tools/mcp/schema.py`).
pub const MCP_TOOL_NAME_PREFIX: &str = "mcp__";

/// Parse a bool-like config value with safe fallback.
///
/// Mirrors `_parse_boolish`: `None` returns `default`; JSON booleans and
/// numbers follow truthiness (YAML `0`/`1` arrive as numbers); strings match
/// the upstream true/false word sets after trim + lowercase; anything else
/// keeps `default` (upstream logs a warning there; policy here stays silent
/// so status reads never emit).
pub fn parse_boolish(value: Option<&serde_json::Value>, default: bool) -> bool {
    match value {
        None | Some(serde_json::Value::Null) => default,
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else {
                n.as_f64().is_some_and(|f| f != 0.0)
            }
        }
        Some(serde_json::Value::String(s)) => {
            let lowered = s.trim().to_ascii_lowercase();
            match lowered.as_str() {
                "true" | "1" | "yes" | "on" => true,
                "false" | "0" | "no" | "off" => false,
                _ => default,
            }
        }
        Some(_) => default,
    }
}

/// Whether `mcp_servers.<name>` is on. Mirrors `mcp_server_enabled`: absent,
/// null, or unparseable `enabled` reads on; legacy `disabled: true` wins off.
pub fn mcp_server_enabled(
    enabled: Option<&serde_json::Value>,
    disabled: Option<&serde_json::Value>,
) -> bool {
    parse_boolish(enabled, true) && !parse_boolish(disabled, false)
}

/// Whether `mcp_servers.<name>.lazy` defers connect to first tool use.
/// Default off, same per-server key pattern as `idle_timeout_seconds`.
pub fn resolve_server_lazy(lazy: Option<&serde_json::Value>) -> bool {
    parse_boolish(lazy, false)
}

/// Whether a server opted into `supports_parallel_tool_calls`.
pub fn resolve_parallel_opt_in(value: Option<&serde_json::Value>) -> bool {
    parse_boolish(value, false)
}

/// Resolve `mcp.discovery_concurrency`: `0` means unlimited; a boolean,
/// non-integer, or negative value falls back to the default (upstream warns
/// there). `None` (key absent) is the default.
pub fn resolve_discovery_concurrency(raw: Option<&serde_json::Value>) -> usize {
    match raw {
        None | Some(serde_json::Value::Null) => DISCOVERY_CONNECT_CONCURRENCY_DEFAULT,
        Some(serde_json::Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                if i < 0 {
                    DISCOVERY_CONNECT_CONCURRENCY_DEFAULT
                } else {
                    i as usize
                }
            } else if let Some(u) = n.as_u64() {
                usize::try_from(u).unwrap_or(DISCOVERY_CONNECT_CONCURRENCY_DEFAULT)
            } else {
                DISCOVERY_CONNECT_CONCURRENCY_DEFAULT
            }
        }
        Some(_) => DISCOVERY_CONNECT_CONCURRENCY_DEFAULT,
    }
}

/// Backoff after `failures` consecutive connect failures (1-based).
///
/// Mirrors `_record_connect_failure`: `min(BASE * 2^(n-1), MAX)`. Zero
/// failures means no backoff.
pub fn connect_backoff_secs(failures: u64) -> f64 {
    if failures == 0 {
        return 0.0;
    }
    let shift = failures.saturating_sub(1).min(10);
    let backoff = CONNECT_RETRY_BASE_BACKOFF_SECS * 2_f64.powi(shift as i32);
    backoff.min(CONNECT_RETRY_MAX_BACKOFF_SECS)
}

/// Per-server connect-retry state behind `_server_connect_failures` and
/// `_server_connect_retry_after`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConnectCooldown {
    /// Consecutive failures; cleared on success.
    pub failures: u64,
    /// `time.monotonic()` deadline before the next attempt.
    pub retry_after: f64,
}

impl ConnectCooldown {
    /// Stamp a failure at monotonic `now`.
    pub fn record_failure(&mut self, now_monotonic: f64) {
        self.failures = self.failures.saturating_add(1);
        self.retry_after = now_monotonic + connect_backoff_secs(self.failures);
    }

    /// Clear after a successful connection.
    pub fn clear(&mut self) {
        self.failures = 0;
        self.retry_after = 0.0;
    }

    /// True while `now` is still inside the retry cooldown.
    pub fn is_active(&self, now_monotonic: f64) -> bool {
        self.retry_after > now_monotonic
    }
}

/// Transport label from config shape: `"url" in config` is HTTP, else stdio.
pub fn infer_transport(has_url: bool) -> &'static str {
    if has_url { "http" } else { "stdio" }
}

/// Status ladder in `get_mcp_status`, highest precedence first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerStatus {
    Connected,
    Disabled,
    Connecting,
    Failed,
    Lazy,
    Configured,
}

impl ServerStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Connected => "connected",
            Self::Disabled => "disabled",
            Self::Connecting => "connecting",
            Self::Failed => "failed",
            Self::Lazy => "lazy",
            Self::Configured => "configured",
        }
    }
}

/// Classify one server. `failed_or_parked` covers a recorded connect error
/// or a connected-but-parked task; an in-flight or failed first-use connect
/// outranks `lazy`, matching upstream.
pub fn classify_server_status(
    live: bool,
    enabled: bool,
    connecting: bool,
    failed_or_parked: bool,
    lazy: bool,
) -> ServerStatus {
    if live {
        ServerStatus::Connected
    } else if !enabled {
        ServerStatus::Disabled
    } else if connecting {
        ServerStatus::Connecting
    } else if failed_or_parked {
        ServerStatus::Failed
    } else if lazy {
        ServerStatus::Lazy
    } else {
        ServerStatus::Configured
    }
}

/// One `get_mcp_status` entry. `tools` and `error` follow the same branch as
/// `status`: live reports the live count, failed reports the recorded error,
/// lazy reports the cached count; `needs_auth` marks a parked OAuth server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerStatusEntry {
    pub name: String,
    pub transport: &'static str,
    pub tools: usize,
    pub connected: bool,
    pub disabled: bool,
    pub status: ServerStatus,
    pub error: Option<String>,
    pub needs_auth: bool,
}

/// Build one status entry from already-resolved runtime flags.
pub fn status_entry(
    name: &str,
    has_url: bool,
    live_tools: usize,
    lazy_tools: usize,
    live: bool,
    enabled: bool,
    connecting: bool,
    failed_or_parked: bool,
    lazy: bool,
    connect_error: Option<String>,
    needs_auth: bool,
) -> ServerStatusEntry {
    let status = classify_server_status(live, enabled, connecting, failed_or_parked, lazy);
    let (tools, connected, error) = match status {
        ServerStatus::Connected => (live_tools, true, None),
        ServerStatus::Failed => (0, false, connect_error),
        ServerStatus::Lazy => (lazy_tools, false, None),
        _ => (0, false, None),
    };
    ServerStatusEntry {
        name: name.to_string(),
        transport: infer_transport(has_url),
        tools,
        connected,
        disabled: status == ServerStatus::Disabled,
        status,
        error,
        needs_auth,
    }
}

/// Whether `tool_name` names a parallel-safe server's tool.
///
/// Mirrors `is_mcp_tool_parallel_safe`: names outside `mcp__` are never
/// parallel-safe; otherwise the registry's `server_for_tool` mapping decides
/// against this profile's own opt-in set (never another profile's).
pub fn is_parallel_safe_tool(
    tool_name: &str,
    server_for_tool: Option<&str>,
    parallel_safe_servers: &HashSet<String>,
) -> bool {
    if !tool_name.starts_with(MCP_TOOL_NAME_PREFIX) {
        return false;
    }
    match server_for_tool {
        Some(server) => parallel_safe_servers.contains(server),
        None => false,
    }
}

/// Per-server connect predicate behind `_select_new_servers`: enabled, not
/// already known (live, connecting, or lazy-registered), and outside the
/// retry cooldown.
pub fn is_connect_candidate(
    known: bool,
    enabled: bool,
    cooldown_active: bool,
) -> bool {
    enabled && !known && !cooldown_active
}

/// Discovery-pass timeout budget in seconds: `min(120 * waves, 300)` where
/// `waves = ceil(n / cap)`; cap `0` (unlimited) is a single wave.
pub fn discovery_pass_timeout_secs(num_servers: usize, concurrency_cap: usize) -> u64 {
    if num_servers == 0 {
        return 0;
    }
    let cap = if concurrency_cap == 0 {
        num_servers
    } else {
        concurrency_cap
    };
    let waves = num_servers.div_ceil(cap).max(1) as u64;
    (DISCOVERY_PASS_WAVE_SECS * waves).min(DISCOVERY_PASS_MAX_SECS)
}
