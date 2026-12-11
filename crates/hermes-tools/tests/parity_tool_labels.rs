//! Parity oracles for tools/tool_labels.rs.
//!
//! Mirrors upstream tools/tool_labels.py @ a6d60ed (163 LOC; the module is
//! the oracle — upstream has no dedicated test file for it).
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_tool_labels
//! (deferred — agent execution disabled).

use hermes_tools::tool_labels::{
    app_title, clear_preview_provider, clear_tool_verb_provider, label_for_tool_name,
    labels_for_call, set_preview_provider, set_tool_verb_provider, BRIDGE_TOOL_NAMES,
    CONNECTOR_EMOJI, DEFAULT_TOOL_EMOJI, DESCRIBE_EMOJI, MCP_EMOJI, SEARCH_EMOJI,
};
use serde_json::json;

fn args(v: serde_json::Value) -> Option<serde_json::Value> {
    Some(v)
}

#[test]
fn bridge_names_and_emoji_constants() {
    assert_eq!(BRIDGE_TOOL_NAMES, ["tool_call", "tool_search", "tool_describe"]);
    assert_eq!(CONNECTOR_EMOJI, "🔗");
    assert_eq!(MCP_EMOJI, "🔌");
    assert_eq!(SEARCH_EMOJI, "🔎");
    assert_eq!(DESCRIBE_EMOJI, "📖");
    assert_eq!(DEFAULT_TOOL_EMOJI, "⚡");
}

#[test]
fn app_title_known_slugs_case_insensitive() {
    assert_eq!(app_title("slack"), "Slack");
    assert_eq!(app_title("SLACK"), "Slack");
    assert_eq!(app_title("github"), "GitHub");
    assert_eq!(app_title("googledrive"), "Google Drive");
    assert_eq!(app_title("stripe_mcp"), "Stripe");
}

#[test]
fn app_title_fallback_title_cases_words() {
    assert_eq!(app_title("my-app"), "My App");
    assert_eq!(app_title("my_app"), "My App");
    assert_eq!(app_title("my app"), "My App");
    assert_eq!(app_title("  "), "");
}

#[test]
fn label_blank_name_is_none() {
    assert_eq!(label_for_tool_name("", None), None);
    assert_eq!(label_for_tool_name("   ", None), None);
}

#[test]
fn label_local_tool_text_and_payload() {
    clear_tool_verb_provider();
    clear_preview_provider();
    let label = label_for_tool_name("read_file", None).expect("local label");
    assert_eq!(label.kind, "tool");
    assert_eq!(label.app, "Read File");
    assert_eq!(label.action, "");
    assert_eq!(label.text(), "Read File");
    assert_eq!(label.emoji, DEFAULT_TOOL_EMOJI);
    assert_eq!(label.name, "read_file");
    assert_eq!(label.preview, "");
    let payload = label.as_payload();
    assert_eq!(payload["kind"], json!("tool"));
    assert_eq!(payload["app"], json!("Read File"));
    assert_eq!(payload["action"], json!(""));
    assert_eq!(payload["emoji"], json!(DEFAULT_TOOL_EMOJI));
    assert_eq!(payload["text"], json!("Read File"));
    assert_eq!(payload["name"], json!("read_file"));
    assert_eq!(payload["preview"], json!(""));
}

#[test]
fn label_local_tool_uses_verb_and_preview_seams() {
    set_tool_verb_provider(|name| {
        if name == "terminal" {
            Some("Running".to_string())
        } else {
            None
        }
    });
    set_preview_provider(|_, _| Some("ls".to_string()));
    let label = label_for_tool_name(
        "terminal",
        args(json!({"command": "ls"})),
    )
    .expect("local label");
    assert_eq!(label.app, "Running");
    assert_eq!(label.preview, "ls");
    assert_eq!(label.text(), "Running");
    clear_tool_verb_provider();
    clear_preview_provider();
}

#[test]
fn label_arg_preview_requires_nonempty_object() {
    set_preview_provider(|_, _| Some("should-not-fire".to_string()));
    assert_eq!(label_for_tool_name("x", args(json!({"a": 1}))).unwrap().preview, "should-not-fire");
    assert_eq!(label_for_tool_name("x", args(json!({}))).unwrap().preview, "");
    assert_eq!(label_for_tool_name("x", args(json!([1]))).unwrap().preview, "");
    assert_eq!(label_for_tool_name("x", None).unwrap().preview, "");
    clear_preview_provider();
}

#[test]
fn label_connector_strips_vendor_prefix_and_titles_app() {
    let label = label_for_tool_name("connectors__slack__SLACK_POST_MESSAGE", None).expect("connector");
    assert_eq!(label.kind, "connector");
    assert_eq!(label.app, "Slack");
    assert_eq!(label.action, "post message");
    assert_eq!(label.emoji, CONNECTOR_EMOJI);
    assert_eq!(label.text(), "Slack · post message");
}

#[test]
fn label_connector_alias_suffix() {
    let label = label_for_tool_name(
        "connectors__slack__post_message",
        args(json!({"connector_alias": "work"})),
    )
    .expect("connector");
    assert_eq!(label.action, "post message (work)");
    assert_eq!(label.text(), "Slack · post message (work)");
}

#[test]
fn label_connector_blank_alias_ignored() {
    let label = label_for_tool_name(
        "connectors__slack__post_message",
        args(json!({"connector_alias": "   "})),
    )
    .expect("connector");
    assert_eq!(label.action, "post message");
}

#[test]
fn label_mcp_splits_server_and_tool() {
    let label = label_for_tool_name("mcp__github__create_issue", None).expect("mcp");
    assert_eq!(label.kind, "mcp");
    assert_eq!(label.app, "GitHub");
    assert_eq!(label.action, "create issue");
    assert_eq!(label.emoji, MCP_EMOJI);
    assert_eq!(label.text(), "GitHub · create issue");
}

#[test]
fn label_mcp_without_tool_falls_through_to_local() {
    clear_tool_verb_provider();
    let label = label_for_tool_name("mcp__lonely", None).expect("local fallback");
    assert_eq!(label.kind, "tool");
    assert_eq!(label.name, "mcp__lonely");
}

#[test]
fn bridge_search_single_string_query() {
    let labels = labels_for_call("tool_search", args(json!({"queries": "find files"})));
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].app, "Searching tools");
    assert_eq!(labels[0].action, "find files");
    assert_eq!(labels[0].emoji, SEARCH_EMOJI);
    assert_eq!(labels[0].text(), "Searching tools · find files");
}

#[test]
fn bridge_search_first_nonblank_query_wins() {
    let labels = labels_for_call(
        "tool_search",
        args(json!({"queries": ["  ", "second", "third"]})),
    );
    assert_eq!(labels[0].action, "second");
    let labels = labels_for_call("tool_search", args(json!({})));
    assert_eq!(labels[0].action, "");
    let labels = labels_for_call("tool_search", args(json!({"queries": 42})));
    assert_eq!(labels[0].action, "");
}

#[test]
fn bridge_describe_counts() {
    let labels = labels_for_call("tool_describe", args(json!({"names": "read_file"})));
    assert_eq!(labels[0].action, "1 tool");
    let labels = labels_for_call("tool_describe", args(json!({"names": ["a", "b"]})));
    assert_eq!(labels[0].action, "2 tools");
    let labels = labels_for_call("tool_describe", args(json!({})));
    assert_eq!(labels[0].action, "0 tools");
    assert_eq!(labels[0].app, "Reading tool details");
    assert_eq!(labels[0].emoji, DESCRIBE_EMOJI);
}

#[test]
fn labels_non_bridge_connector_passes_local_filtered() {
    let labels = labels_for_call(
        "connectors__slack__post_message",
        args(json!({})),
    );
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].kind, "connector");
    let labels = labels_for_call("read_file", args(json!({})));
    assert!(labels.is_empty());
}

#[test]
fn labels_tool_call_single_and_list() {
    let labels = labels_for_call(
        "tool_call",
        args(json!({"name": "connectors__slack__post_message", "arguments": {}})),
    );
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].kind, "connector");
    let labels = labels_for_call(
        "tool_call",
        args(json!({"calls": [
            {"name": "mcp__github__create_issue", "arguments": {}},
            {"name": "", "arguments": {"q": "x"}},
        ]})),
    );
    assert_eq!(labels.len(), 2);
    assert_eq!(labels[0].kind, "mcp");
    assert_eq!(labels[1].app, "Unnamed call");
    assert_eq!(labels[1].name, "");
}

#[test]
fn labels_tool_call_non_dict_entry_is_unnamed() {
    let labels = labels_for_call("tool_call", args(json!({"calls": [42]})));
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].app, "Unnamed call");
}
