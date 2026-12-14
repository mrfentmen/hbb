//! Per-call deadline floors: a tool that declares how long one call may block
//! has the executor's generic deadline raised to clear it.
//!
//! PARITY: `agent/tool_executor_deadline.py` @ a6d60ed (whole module, 33 LOC).
//! Upstream's `declared_deadline_floor` looks the declaration up on the global
//! `tools.registry`. Rust passes that lookup in as `floor_lookup`: the
//! `hermes-tools::ToolEntry` floor field is another lane's surface, so no
//! registry stub is introduced here. A lookup returning `None` means the tool
//! declared no finite positive floor, matching `ToolRegistry.get_deadline_floor`.
//! The caller owns arming the resulting deadline on its worker wait.

use serde_json::Value;

/// PARITY: `_DECLARED_DEADLINE_GRACE_S` (upstream line 8). The tool's own
/// timeout fires first and returns its partial output; the generic guard would
/// discard that and report only `tool_timeout`.
pub const DECLARED_DEADLINE_GRACE_S: f64 = 5.0;

/// Lower bound this call's deadline must clear, from the tool's own declaration.
///
/// PARITY: `declared_deadline_floor` (upstream lines 11–16). `floor_lookup` is
/// `registry.get_deadline_floor(name, args)` for this call.
pub fn declared_deadline_floor(
    name: &str,
    args: &Value,
    floor_lookup: impl Fn(&str, &Value) -> Option<f64>,
) -> Option<f64> {
    floor_lookup(name, args).map(|floor| floor + DECLARED_DEADLINE_GRACE_S)
}

/// Raise `generic` to `floor`.
///
/// PARITY: `deadline_with_floor` (upstream lines 19–24). A disabled generic
/// deadline (`None`) stays unbounded: a floor only ever lengthens a deadline,
/// it never introduces one. Comparison mirrors Python's `max(generic, floor)`.
pub fn deadline_with_floor(generic: Option<f64>, floor: Option<f64>) -> Option<f64> {
    match (generic, floor) {
        (Some(generic), Some(floor)) => Some(if floor > generic { floor } else { generic }),
        (generic, _) => generic,
    }
}

/// One parsed call in a concurrent batch, carrying the fields `batch_deadline`
/// reads from upstream's `_parse_tool_call` result.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedCall {
    pub name: String,
    pub args: Value,
    pub parse_error: bool,
}

/// One deadline covers a whole concurrent batch, so it has to clear the longest
/// budget any member declared.
///
/// PARITY: `batch_deadline` (upstream lines 27–33). Calls with a parse error are
/// skipped: they have no usable name or args to declare a floor.
pub fn batch_deadline(
    generic: Option<f64>,
    parsed_calls: &[ParsedCall],
    floor_lookup: impl Fn(&str, &Value) -> Option<f64>,
) -> Option<f64> {
    let mut deadline = generic;
    for call in parsed_calls {
        if call.parse_error {
            continue;
        }
        let floor = declared_deadline_floor(&call.name, &call.args, &floor_lookup);
        deadline = deadline_with_floor(deadline, floor);
    }
    deadline
}
