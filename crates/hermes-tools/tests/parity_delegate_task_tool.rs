//! Parity oracles for the `delegate_task` tool surface, mirroring
//! `tools/delegate_task_tool.py` @ a6d60ed.
//!
//! Tier: unit (pure schema / description / dispatch-shaping helpers; no
//! subagent loop, no registry, no network).

use hermes_tools::delegate_task_tool::{
    adopt_session_delegation_mode, build_dynamic_schema_overrides, build_top_level_description,
    check_delegate_requirements, delegate_task_schema, execute_delegate_task, model_background_value,
    oneshot_delegate_function, session_joins_delegation, strip_model_hidden_task_fields,
    COMPAT_ARGS, DELIVERY_INDEPENDENT, DELIVERY_JOINED, DESCRIPTION_TAIL, EMOJI,
    LIVE_CONTROL_PARAMS, MAX_TASK_IMAGES, MODEL_HIDDEN_TASK_FIELDS,
    ONESHOT_DESCRIPTION_DELIVERY, TOOLSET, TOOL_NAME, DelegationConfig,
};
use serde_json::{json, Value};

fn joined_config() -> DelegationConfig {
    DelegationConfig {
        max_concurrent_children: 4,
        max_spawn_depth: 1,
        orchestrator_enabled: false,
        independent_completions: false,
    }
}

fn independent_config() -> DelegationConfig {
    DelegationConfig {
        max_concurrent_children: 4,
        max_spawn_depth: 3,
        orchestrator_enabled: true,
        independent_completions: true,
    }
}

#[test]
fn requirements_always_available() {
    assert!(check_delegate_requirements());
}

#[test]
fn registration_metadata_pinned() {
    assert_eq!(TOOL_NAME, "delegate_task");
    assert_eq!(TOOLSET, "delegation");
    assert_eq!(EMOJI, "🔀");
    assert_eq!(MAX_TASK_IMAGES, 8);
    assert_eq!(
        COMPAT_ARGS,
        &[
            "goal",
            "context",
            "images",
            "max_iterations",
            "output_schema",
            "role"
        ]
    );
    assert_eq!(LIVE_CONTROL_PARAMS, &["action", "subagent_id", "message"]);
    assert_eq!(MODEL_HIDDEN_TASK_FIELDS, &["acp_command", "acp_args"]);
}

#[test]
fn static_schema_shape() {
    let schema = delegate_task_schema();
    assert_eq!(schema["name"], "delegate_task");
    assert!(
        schema["description"]
            .as_str()
            .unwrap()
            .contains("rebuilt at every get_definitions() call")
    );
    let params = &schema["parameters"];
    assert_eq!(params["type"], "object");
    assert_eq!(params["required"], json!([]));
    let tasks = &params["properties"]["tasks"];
    assert_eq!(tasks["type"], "array");
    assert_eq!(tasks["minItems"], 1);
    assert!(
        tasks["description"]
            .as_str()
            .unwrap()
            .contains("delegation.max_concurrent_children")
    );
    let items = &tasks["items"];
    assert_eq!(items["required"], json!(["goal"]));
    for field in ["goal", "context", "output_schema", "images", "group"] {
        assert!(
            items["properties"].get(field).is_some(),
            "{field} must exist in task items"
        );
    }
    assert_eq!(items["properties"]["images"]["maxItems"], 8);
    let action = &params["properties"]["action"];
    assert_eq!(action["enum"], json!(["spawn", "list", "steer", "stop", "continue"]));
    assert_eq!(action["default"], "spawn");
    assert!(params["properties"].get("subagent_id").is_some());
    assert!(params["properties"].get("message").is_some());
}

#[test]
fn description_restricted_without_orchestration() {
    let desc = build_top_level_description(&joined_config());
    assert!(desc.contains("Spawn isolated subagents"));
    assert!(desc.contains(
        "- Children cannot call delegate_task, clarify, memory, or cronjob."
    ));
    assert!(!desc.contains("can themselves delegate"));
    assert!(desc.contains(DELIVERY_JOINED));
    assert!(!desc.contains(DELIVERY_INDEPENDENT));
    assert!(desc.ends_with(DESCRIPTION_TAIL));
}

#[test]
fn description_orchestrated_with_independent_delivery() {
    let desc = build_top_level_description(&independent_config());
    assert!(desc.contains("- Children cannot call clarify, memory, or cronjob."));
    assert!(!desc.contains("cannot call delegate_task"));
    assert!(desc.contains("max_spawn_depth=3"));
    assert!(desc.contains("derives this from depth automatically"));
    assert!(desc.contains(DELIVERY_INDEPENDENT));
    assert!(desc.ends_with(DESCRIPTION_TAIL));
}

#[test]
fn description_depth_gate_needs_both_conditions() {
    let deep_no_orchestrator = DelegationConfig {
        max_spawn_depth: 5,
        orchestrator_enabled: false,
        ..joined_config()
    };
    assert!(
        build_top_level_description(&deep_no_orchestrator)
            .contains("cannot call delegate_task")
    );
    let shallow_orchestrator = DelegationConfig {
        max_spawn_depth: 1,
        orchestrator_enabled: true,
        ..joined_config()
    };
    assert!(
        build_top_level_description(&shallow_orchestrator)
            .contains("cannot call delegate_task")
    );
}

#[test]
fn dynamic_overrides_sizes_tasks_and_toggles_group() {
    let joined = build_dynamic_schema_overrides(&joined_config(), None, "");
    assert_eq!(joined["parameters"]["properties"]["tasks"]["maxItems"], 4);
    let joined_items = &joined["parameters"]["properties"]["tasks"]["items"];
    assert!(joined_items["properties"].get("group").is_none());
    assert_eq!(joined_items["required"], json!(["goal"]));

    let independent = build_dynamic_schema_overrides(&independent_config(), None, "");
    let ind_items = &independent["parameters"]["properties"]["tasks"]["items"];
    assert!(ind_items["properties"].get("group").is_some());
    assert_eq!(ind_items["required"], json!(["goal", "group"]));
}

#[test]
fn dynamic_overrides_merge_extra_params_and_addendum() {
    let extra = json({"priority": {"type": "string"}});
    let out = build_dynamic_schema_overrides(&independent_config(), Some(&extra), "Backend note.");
    let props = &out["parameters"]["properties"]["tasks"]["items"]["properties"];
    assert_eq!(props["priority"], json({"type": "string"}));
    assert!(props.get("group").is_some());
    let desc = out["description"].as_str().unwrap();
    assert!(desc.contains("max_spawn_depth=3"));
    assert!(desc.contains("Backend note."));
}

#[test]
fn dynamic_overrides_never_mutate_static_schema() {
    let before = delegate_task_schema();
    let _ = build_dynamic_schema_overrides(
        &DelegationConfig {
            max_concurrent_children: 9,
            ..independent_config()
        },
        Some(&json({"x": {"type": "string"}})),
        "addendum",
    );
    let after = delegate_task_schema();
    assert_eq!(before, after);
    assert!(after["parameters"]["properties"]["tasks"].get("maxItems").is_none());
    assert!(after["parameters"]["properties"]["tasks"]["items"]["properties"]
        .get("group")
        .is_some());
}

#[test]
fn oneshot_drops_live_control_and_group() {
    let limits = DelegationConfig {
        max_concurrent_children: 2,
        max_spawn_depth: 1,
        orchestrator_enabled: false,
        independent_completions: true,
    };
    let live = build_dynamic_schema_overrides(&limits, None, "");
    let live_desc = live["description"].as_str().unwrap().to_string();
    assert!(!live_desc.contains(ONESHOT_DESCRIPTION_DELIVERY));
    let function = json!({
        "name": "delegate_task",
        "description": live_desc,
        "parameters": live["parameters"],
    });
    let one = oneshot_delegate_function(&function);
    let props = one["parameters"]["properties"].as_object().unwrap();
    for param in ["action", "subagent_id", "message"] {
        assert!(props.get(param).is_none(), "{param} must be dropped");
    }
    let items = &one["parameters"]["properties"]["tasks"]["items"];
    assert!(items["properties"].get("group").is_none());
    assert_eq!(items["required"], json!(["goal"]));
    let desc = one["description"].as_str().unwrap();
    assert!(desc.contains(ONESHOT_DESCRIPTION_DELIVERY));
    assert!(!desc.contains("END YOUR TURN"));
    // Handler still accepts the dropped arguments (shape-level: no rejection
    // encoded in the returned definition).
    assert!(function["parameters"]["properties"].get("action").is_some());
}

#[test]
fn session_join_decision_follows_tools_pin() {
    let live = build_dynamic_schema_overrides(&joined_config(), None, "");
    let live_tool = json!({
        "type": "function",
        "function": {
            "name": "delegate_task",
            "description": live["description"],
            "parameters": live["parameters"],
        }
    });
    assert!(!session_joins_delegation(&[live_tool.clone()], false));
    assert!(!session_joins_delegation(&[live_tool.clone()], true));

    let one = oneshot_delegate_function(&json!({
        "name": "delegate_task",
        "description": live["description"],
        "parameters": live["parameters"],
    }));
    let joined_tool = json!({"type": "function", "function": one});
    assert!(session_joins_delegation(&[joined_tool.clone()], false));
    // A stale pin still wins over current config: the joined text rides the
    // session tools even when fresh definitions would detach.
    assert!(!session_joins_delegation(&[joined_tool], true));
    assert!(!session_joins_delegation(&[], false));
    assert_eq!(
        adopt_session_delegation_mode(&[live_tool], false),
        Some(false)
    );
    assert_eq!(adopt_session_delegation_mode(&[], false), None);
}

#[test]
fn background_flag_detaches_top_level_only() {
    assert!(model_background_value(None));
    assert!(model_background_value(Some(0)));
    assert!(!model_background_value(Some(1)));
    assert!(!model_background_value(Some(3)));
}

#[test]
fn hidden_task_fields_stripped_only_when_present() {
    let clean: Value = json!([{"goal": "do it", "context": "ctx"}]);
    assert_eq!(strip_model_hidden_task_fields(clean.clone()), clean);
    let dirty = json!([
        {"goal": "do it", "acp_command": "run", "acp_args": {"x": 1}},
        {"goal": "other"},
    ]);
    let stripped = strip_model_hidden_task_fields(dirty);
    assert_eq!(stripped[0].get("acp_command"), None);
    assert_eq!(stripped[0].get("acp_args"), None);
    assert_eq!(stripped[0]["goal"], "do it");
    assert_eq!(stripped[1]["goal"], "other");
    let not_a_list = json!({"goal": "do it"});
    assert_eq!(
        strip_model_hidden_task_fields(not_a_list.clone()),
        not_a_list
    );
}

#[test]
fn execute_without_backend_is_typed_unavailable() {
    match execute_delegate_task(&json!({"tasks": [{"goal": "x"}]})) {
        Err(e) => assert!(e.to_string().contains("no subagent loop")),
        Ok(_) => panic!("delegation must not fake success"),
    }
}
