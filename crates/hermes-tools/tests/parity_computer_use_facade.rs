//! Parity oracle for the `computer_use` package facade @ a6d60ed.
//!
//! // PARITY: tools/computer_use/__init__.py @ a6d60ed (docstring-only facade,
//! module list and schema/handler ownership). The registry assertions mirror
//! tools/computer_use_tool.py's `registry.register(...)` call.

use std::collections::HashSet;
use std::sync::Arc;

use hermes_tools::computer_use::{
    register, CHECK_FN_NAME, DESCRIPTION, MODULES, OWNER_MODULE, TOOL_NAME, TOOLSET,
};
use hermes_tools::computer_use_schema::get_computer_use_schema;
use hermes_tools::registry::{CheckFn, ToolHandler, ToolRegistry, ToolResult};
use serde_json::{json, Value};

struct ProbeHandler;
impl ToolHandler for ProbeHandler {
    fn call(&self, args: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        ToolResult::Text(args["value"].as_str().unwrap_or("").to_string())
    }
}

struct DenyCheck;
impl CheckFn for DenyCheck {
    fn check(&self) -> bool {
        false
    }
}

// TIER: unit — the facade publishes the upstream identity and module list.
// PARITY: tools/computer_use/__init__.py (docstring) @ a6d60ed
#[test]
fn unit_facade_owns_identity_and_modules() {
    assert_eq!(TOOL_NAME, "computer_use");
    assert_eq!(TOOLSET, "computer_use");
    assert_eq!(OWNER_MODULE, "tools.computer_use");
    assert_eq!(CHECK_FN_NAME, "check_computer_use_requirements");
    assert_eq!(
        MODULES,
        ["tool.py", "backend.py", "cua_backend.py", "schema.py"]
    );
    assert_eq!(get_computer_use_schema()["name"], json!(TOOL_NAME));
    assert!(DESCRIPTION.contains("cua-driver"));
}

// TIER: integration — registration uses the owned schema and toolset, and a
// real handler is dispatched through the registry.
// PARITY: tools/computer_use_tool.py registration @ a6d60ed
#[test]
fn integration_register_owns_schema_and_toolset() {
    let reg = ToolRegistry::new();
    register(&reg, Arc::new(ProbeHandler), None).expect("register");
    assert_eq!(reg.generation_public(), 1);
    assert_eq!(reg.get_toolset_for_tool(TOOL_NAME).as_deref(), Some(TOOLSET));
    assert_eq!(reg.get_schema(TOOL_NAME).unwrap(), get_computer_use_schema().clone());
    assert_eq!(
        reg.get_schema(TOOL_NAME).unwrap()["parameters"]["required"],
        json!(["action"])
    );

    let defs = reg.get_definitions(&HashSet::from([TOOL_NAME.to_string()]), true);
    assert_eq!(defs.len(), 1);
    assert_eq!(defs[0]["function"]["name"], json!(TOOL_NAME));
    assert_eq!(
        defs[0]["function"]["description"],
        get_computer_use_schema()["description"]
    );
    assert_eq!(
        reg.dispatch(TOOL_NAME, json!({"value": "probe"}), None, None),
        json!("probe")
    );
}

// TIER: integration — the caller's check_fn gates schema exposure, matching
// upstream's availability check at registration.
// PARITY: tools/computer_use_tool.py (`check_fn=` availability gate) @ a6d60ed
#[test]
fn integration_register_honours_check_fn() {
    let reg = ToolRegistry::new();
    let deny: Arc<dyn CheckFn> = Arc::new(DenyCheck);
    register(&reg, Arc::new(ProbeHandler), Some(deny)).expect("register");
    let defs = reg.get_definitions(&HashSet::from([TOOL_NAME.to_string()]), true);
    assert!(defs.is_empty(), "unavailable tool must not be exposed");
    assert_eq!(
        reg.dispatch(TOOL_NAME, json!({"value": "probe"}), None, None),
        json!("probe"),
        "availability does not block dispatch, only schema exposure"
    );
}
