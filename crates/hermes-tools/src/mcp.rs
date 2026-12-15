//! MCP client package facade: the configured MCP servers and their tools.
//!
//! PARITY: `tools/mcp/__init__.py` @ a6d60ed (29 LOC, docstring-only facade).
//!
//! Upstream imports nothing: callers import the module they need, so loading
//! one module does not load the rest. This facade publishes the documented
//! module manifest and resolves a module's purpose at call time. Sibling
//! modules (`mcp_client`, `mcp_schema_cache`, `mcp_dashboard_oauth`, ...) stay
//! independently addressable in `hermes_tools`; this module re-exports none.
//!
//! DIVERGENCE: Rust has no import-time side effects, so the upstream lazy-load
//! property needs no loader here; the manifest is data, not an importer.

/// Upstream MCP modules in docstring order, each with its documented job.
pub const MODULES: &[(&str, &str)] = &[
    (
        "client",
        "shared connection state, MCPServerTask, SDK loading; read back at call time through common._OriginProxy",
    ),
    (
        "config",
        "server config loading, ${VAR} interpolation, the stdio launch environment",
    ),
    (
        "discovery",
        "connect and discover (register_mcp_servers, discover_mcp_tools), lazy start",
    ),
    (
        "registration",
        "a server's tools into the tool registry, with trust metadata",
    ),
    (
        "handlers",
        "registry-facing call handlers and the per-call recovery ladder",
    ),
    ("schema", "schema normalisation and tool naming"),
    ("schema_cache", "the per-server schema cache"),
    ("content", "result content blocks rendered as model-facing text"),
    (
        "transport",
        "stdio spawn (after osv_check), Streamable HTTP and SSE bring-up",
    ),
    ("server_run", "the long-lived MCPServerTask.run state machine"),
    ("health", "keepalive, list_changed refresh"),
    ("liveness", "liveness parsing and descriptions"),
    ("lifecycle", "stdio child tracking and shutdown"),
    ("loop", "the background event loop"),
    (
        "errors",
        "connection and transport error classification, URL validation",
    ),
    ("sampling", "server-initiated sampling requests"),
    ("elicitation_form", "server-initiated elicitation requests"),
    ("events", "the MCP Events client and webhook delivery"),
    ("costs", "declared per-tool costs and the per-chat spend tally"),
    ("scope", "connection-ledger keys under a profile multiplexer"),
    (
        "node_abi",
        "stdio servers whose native addon was built for another Node.js",
    ),
    ("oauth", "the OAuth 2.1 client"),
    ("oauth_manager", "per-server OAuth state"),
    ("oauth_provider", "SDK provider customisations"),
    ("oauth_device", "device login"),
    ("dashboard_oauth", "the dashboard callback bridge"),
    (
        "osv_check",
        "the OSV malware check on a package before a stdio spawn",
    ),
    ("common", "small helpers shared by the modules above"),
];

/// Purpose of a documented MCP module, or `None` for an unknown name.
pub fn module_purpose(name: &str) -> Option<&'static str> {
    MODULES
        .iter()
        .find(|(module, _)| *module == name)
        .map(|(_, purpose)| *purpose)
}
