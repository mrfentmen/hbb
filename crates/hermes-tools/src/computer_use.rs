//! Computer-use toolset facade — universal (any-model) desktop control via
//! cua-driver.
//!
//! PARITY: tools/computer_use/__init__.py @ a6d60ed (12 LOC, docstring-only
//! package facade). Upstream exports no behavior here: sibling modules own
//! `tool.py` (handler, approval gate, response shaping), `backend.py`
//! (abstract backend + result dataclasses), `cua_backend.py` (default
//! MCP-over-stdio backend and its parse/session/daemon siblings), and
//! `schema.py` (byte-frozen schema).
//!
//! Rust has no package import side effects. The facade's observable ownership
//! is therefore the registry identity and the schema it registers: callers
//! that port the handler pass it to [`register`], which uses the one schema
//! owner ([`crate::computer_use_schema`]) and the upstream registration
//! metadata. No backend or handler is stubbed here.

use std::sync::Arc;

use crate::computer_use_schema::get_computer_use_schema;
use crate::registry::{CheckFn, ToolHandler, ToolRegistry};

/// Upstream tool name (tools/computer_use_tool.py `name=`).
pub const TOOL_NAME: &str = "computer_use";
/// Upstream toolset name (tools/computer_use_tool.py `toolset=`).
pub const TOOLSET: &str = "computer_use";
/// Upstream owner module of the facade.
pub const OWNER_MODULE: &str = "tools.computer_use";
/// Upstream check_fn identity used by the TTL cache.
pub const CHECK_FN_NAME: &str = "check_computer_use_requirements";
/// Registration description from tools/computer_use_tool.py.
pub const DESCRIPTION: &str = "Universal desktop control via cua-driver (macOS, Windows, Linux). Works with any tool-capable model (Anthropic, OpenAI, OpenRouter, local vLLM, etc.). Background computer-use: does NOT steal the user's cursor or keyboard focus.";
/// Sibling modules named in the upstream facade docstring.
pub const MODULES: [&str; 4] = ["tool.py", "backend.py", "cua_backend.py", "schema.py"];

/// Register the facade's tool with a real handler supplied by the caller.
///
/// PARITY: tools/computer_use_tool.py registration @ a6d60ed (the discovery
/// shim that makes the package's schema reachable through the registry).
/// `requires_env` is empty upstream; plugin override is not allowed.
pub fn register(
    registry: &ToolRegistry,
    handler: Arc<dyn ToolHandler>,
    check_fn: Option<Arc<dyn CheckFn>>,
) -> Result<(), String> {
    registry.register(
        TOOL_NAME,
        TOOLSET,
        get_computer_use_schema().clone(),
        handler,
        check_fn,
        Some(CHECK_FN_NAME),
        Vec::new(),
        Some(DESCRIPTION.to_string()),
        None,
        None,
        None,
        Some(OWNER_MODULE.to_string()),
        false,
    )
}
