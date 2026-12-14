//! Upstream-derived parity for `tools/message_agent_tool.py` @ a6d60ed.
//!
//! Tier: unit.
//!
//! Mirrors `tests/tools/test_bot_mode_dm.py` for the surface this crate owns
//! (the injectable schema, the Bot Chat gate, the envelope, the reply-want,
//! the validation refusals with their exact copy). Delivery (roster
//! resolution, transports, DM files, the background runner) is
//! `bots/dm_delivery.py` and is not re-tested here.
//!
//! DEFERRED (not ported — they exercise `bots/dm_delivery.py`,
//! `bots/dm_coordination.py`, `bots/live_delivery.py` or the relay, not this
//! module): local/peer/relay delivery command shape, canonical admission,
//! waiter/fan-out runners, DM tempfile lifecycle, cancel. Those land with the
//! bots-lane ports.

use hermes_tools::message_agent_tool::{
    addressed_body, check_fan_out, envelope, ensure_message_agent_tool, gate_error_not_bot_chat,
    gate_error_unmanaged, message_agent_authorized, message_agent_tool_schema, message_error,
    message_signature, roster_error, schema_present, validate_message_body, wants_reply,
    BOT_CHAT_TITLE, FAN_OUT_MAX, MESSAGE_AGENT_TOOL_NAME, MESSAGE_MAX_CHARS, NO_REPLY_MARKER,
};
use serde_json::{json, Value};
use std::collections::HashSet;

// --- constants: upstream lines 26-29 + dm_delivery.MESSAGE_MAX_CHARS ---

#[test]
fn tool_name_fan_out_and_body_cap_match_upstream() {
    assert_eq!(MESSAGE_AGENT_TOOL_NAME, "message_agent");
    assert_eq!(FAN_OUT_MAX, 8);
    assert_eq!(MESSAGE_MAX_CHARS, 16000);
    assert_eq!(BOT_CHAT_TITLE, "Bot Chat");
    assert_eq!(NO_REPLY_MARKER, "[no reply needed]");
}

// --- schema: upstream lines 32-86 ---

#[test]
fn schema_has_the_injected_function_shape() {
    let schema = message_agent_tool_schema();
    assert_eq!(schema["type"], json!("function"));
    assert_eq!(schema["function"]["name"], json!("message_agent"));
    assert_eq!(
        schema["function"]["parameters"]["type"],
        json!("object")
    );
    assert_eq!(
        schema["function"]["parameters"]["required"],
        json!(["target"])
    );
    for key in ["target", "message", "constraints", "expecting", "expects_reply", "cancel"] {
        assert!(
            schema["function"]["parameters"]["properties"].get(key).is_some(),
            "missing property {key}"
        );
    }
}

#[test]
fn schema_descriptions_carry_the_upstream_copy_and_bounds() {
    let schema = message_agent_tool_schema();
    let props = &schema["function"]["parameters"]["properties"];
    let desc = schema["function"]["description"].as_str().expect("description");
    assert!(desc.contains("FIRE-AND-FORGET"), "got: {desc}");
    assert!(desc.contains("reply_delivery=\"poll\""), "got: {desc}");
    assert!(desc.contains("'<peer>/<agent>'"), "got: {desc}");
    assert_eq!(
        props["target"]["description"],
        json!("Who to message ('hermes' is the default agent). Up to 8 comma-separated names fan out: one combined reply.")
    );
    assert_eq!(
        props["message"]["description"],
        json!("The message YOU composed for that agent (max 16000 chars). Do not include the 'Message from …' prefix — it is added automatically.")
    );
    assert_eq!(
        props["constraints"]["description"],
        json!("Limits their answer must respect (scope, length, format).")
    );
    assert_eq!(
        props["expecting"]["description"],
        json!("What you need back from them; shown to them as the reply they owe you.")
    );
    assert_eq!(
        props["expects_reply"]["description"],
        json!("false: notify only — no reply comes back and nothing wakes you.")
    );
    assert_eq!(
        props["cancel"]["description"],
        json!("A delivery_id from your own ack: withdraw that queued request or stop the turn it started.")
    );
}

#[test]
fn schema_never_names_a_registered_toolset() {
    // Upstream containment: the schema is injected, never registered. This
    // crate therefore exposes no register function; the schema builds standalone.
    let schema = message_agent_tool_schema();
    assert!(schema.get("toolset").is_none());
}

// --- _envelope: upstream lines 136-141 ---

#[test]
fn envelope_is_the_bare_message_when_nothing_typed() {
    assert_eq!(envelope("  hi  ", "", "   "), "hi");
}

#[test]
fn envelope_labels_constraints_and_the_needed_reply() {
    assert_eq!(
        envelope("status?", "scope: inbox only", "a number"),
        "status?\n\nConstraints: scope: inbox only\nReply needed: a number"
    );
    assert_eq!(
        envelope("hi", "", "a thumbs up"),
        "hi\n\nReply needed: a thumbs up"
    );
    assert_eq!(
        envelope("hi", "short", ""),
        "hi\n\nConstraints: short"
    );
}

#[test]
fn envelope_trims_each_part() {
    assert_eq!(
        envelope("  hi  ", "  short  ", "  soon  "),
        "hi\n\nConstraints: short\nReply needed: soon"
    );
}

// --- _wants_reply: upstream lines 144-146 ---

#[test]
fn wants_reply_accepts_bools_and_their_string_spellings() {
    assert!(wants_reply(&json!(true)));
    assert!(!wants_reply(&json!(false)));
    assert!(wants_reply(&json!("yes")));
    for refusal in ["false", "False", " FALSE ", "0", "no", "No", " NO "] {
        assert!(!wants_reply(&json!(refusal)), "refusal: {refusal}");
    }
    assert!(wants_reply(&json!("")));
    assert!(wants_reply(&json!(1)));
    assert!(!wants_reply(&json!(0)));
    assert!(wants_reply(&json!(Value::Null)));
}

// --- message_agent_authorized: upstream lines 89-103 ---

#[test]
fn authorized_only_for_bot_chat_on_a_managed_install() {
    assert!(message_agent_authorized(true, "Bot Chat", true));
    // Session-stable: surrounding whitespace from the title lookup still gates the same way.
    assert!(message_agent_authorized(true, "  Bot Chat  ", true));
    for title in ["", "My research chat", "Group: room-abc123", "handoff-12ab34cd", "bot chat"] {
        assert!(
            !message_agent_authorized(true, title, true),
            "title must refuse: {title:?}"
        );
    }
    assert!(!message_agent_authorized(true, "Bot Chat", false));
    assert!(!message_agent_authorized(false, "Bot Chat", true));
}

// --- ensure_message_agent_tool: upstream lines 106-133 ---

fn empty_surface() -> (Vec<Value>, HashSet<String>) {
    (Vec::new(), HashSet::new())
}

#[test]
fn ensure_injects_once_with_schema_and_allowlist() {
    let (mut tools, mut valid) = empty_surface();
    assert!(ensure_message_agent_tool(true, "Bot Chat", true, &mut tools, Some(&mut valid)));
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["function"]["name"], json!("message_agent"));
    assert!(valid.contains("message_agent"));

    // Idempotent: second call adds nothing (byte-stable tool list per turn).
    assert!(ensure_message_agent_tool(true, "Bot Chat", true, &mut tools, Some(&mut valid)));
    assert_eq!(tools.len(), 1);
}

#[test]
fn ensure_restores_the_allowlist_when_the_schema_survives_a_refresh() {
    // Upstream #96105: a surface rebuild can keep the schema while the
    // executor allowlist is republished empty; success must restore it.
    let (mut tools, mut valid) = empty_surface();
    assert!(ensure_message_agent_tool(true, "Bot Chat", true, &mut tools, Some(&mut valid)));
    valid.clear();
    assert!(ensure_message_agent_tool(true, "Bot Chat", true, &mut tools, Some(&mut valid)));
    assert!(valid.contains("message_agent"));
    assert_eq!(tools.len(), 1);
}

#[test]
fn ensure_never_injects_outside_bot_chat_or_off_the_managed_install() {
    for title in ["", "My research chat", "Group: room-abc123", "handoff-12ab34cd"] {
        let (mut tools, mut valid) = empty_surface();
        assert!(
            !ensure_message_agent_tool(true, title, true, &mut tools, Some(&mut valid)),
            "title must refuse: {title:?}"
        );
        assert!(tools.is_empty());
        assert!(valid.is_empty());
    }
    let (mut tools, mut valid) = empty_surface();
    assert!(!ensure_message_agent_tool(true, "Bot Chat", false, &mut tools, Some(&mut valid)));
    assert!(tools.is_empty());
    let (mut tools, mut valid) = empty_surface();
    assert!(!ensure_message_agent_tool(false, "Bot Chat", true, &mut tools, Some(&mut valid)));
    assert!(tools.is_empty());
}

#[test]
fn schema_present_mirrors_the_injector_check() {
    let (mut tools, _) = empty_surface();
    assert!(!schema_present(&tools));
    tools.push(message_agent_tool_schema());
    assert!(schema_present(&tools));
    tools.push(json!({"function": {"name": "other"}}));
    assert!(schema_present(&tools));
    assert!(!schema_present(&[json!({"function": {"name": "message-agent"}})]));
}

// --- dispatch guards: upstream lines 161-195 ---

#[test]
fn gate_refusals_carry_the_exact_upstream_copy() {
    let not_chat: Value = serde_json::from_str(&gate_error_not_bot_chat()).expect("json");
    assert_eq!(
        not_chat["error"],
        json!("message_agent is only available in a Bot Mode 'Bot Chat' session. This session is not one; do not retry.")
    );
    assert_eq!(not_chat["reason"], json!("unknown"));

    let unmanaged: Value = serde_json::from_str(&gate_error_unmanaged()).expect("json");
    assert_eq!(
        unmanaged["error"],
        json!("This install is not Bot-Mode-managed (no bot roster); message_agent is unavailable. Do not retry.")
    );
    assert_eq!(unmanaged["reason"], json!("unknown"));
}

#[test]
fn empty_message_is_rejected_before_any_transport() {
    let err: Value = serde_json::from_str(
        &validate_message_body("   ", "", "").expect_err("blank message must refuse"),
    )
    .expect("json");
    assert_eq!(
        err["error"],
        json!("message is required — compose what you want to say to that agent.")
    );
    assert_eq!(err["reason"], json!("unknown"));
}

#[test]
fn oversized_body_names_its_length_and_the_cap() {
    let big = "x".repeat(MESSAGE_MAX_CHARS + 1);
    let err: Value = serde_json::from_str(
        &validate_message_body(&big, "", "").expect_err("oversize must refuse"),
    )
    .expect("json");
    assert_eq!(
        err["error"],
        json!(format!(
            "message too long ({} chars > 16000). Send the essentials; share large content as a file path instead.",
            MESSAGE_MAX_CHARS + 1
        ))
    );
    // The envelope counts, not just the message: typed lines can push it over.
    let filler = "y".repeat(MESSAGE_MAX_CHARS - 10);
    assert!(validate_message_body(&filler, "a very long constraint line that tips the total", "")
        .is_err());
    // At exactly the cap the body passes through enveloped.
    let exact = "z".repeat(MESSAGE_MAX_CHARS);
    assert_eq!(validate_message_body(&exact, "", "").expect("at cap"), exact);
}

#[test]
fn fan_out_past_eight_is_refused_with_the_exact_copy() {
    assert!(check_fan_out(8).is_ok());
    assert!(check_fan_out(0).is_ok());
    let err: Value =
        serde_json::from_str(&check_fan_out(9).expect_err("nine targets")).expect("json");
    assert_eq!(
        err["error"],
        json!("Too many targets (9 > 8); message the ones the task needs.")
    );
    assert_eq!(err["reason"], json!("unknown"));
}

#[test]
fn roster_error_lists_the_teammates_and_peers() {
    let out: Value =
        serde_json::from_str(&roster_error("target is required.", &["researcher", "coder"], &["spark"]))
            .expect("json");
    assert_eq!(out["error"], json!("target is required."));
    assert_eq!(out["teammates"], json!(["researcher", "coder"]));
    assert_eq!(out["peers"], json!(["spark"]));
    assert_eq!(out["reason"], json!("unknown"));
}

#[test]
fn message_error_is_a_typed_refusal() {
    let out: Value = serde_json::from_str(&message_error("boom")).expect("json");
    assert_eq!(out, json!({"error": "boom", "reason": "unknown"}));
}

// --- signature + notify-only body: upstream lines 198-202 ---

#[test]
fn signature_prefix_names_the_friendly_sender_and_the_handle() {
    assert_eq!(
        message_signature("hermes", "hermes"),
        "Message from 🤖 hermes (@hermes): "
    );
    assert_eq!(
        message_signature("Maia", "hermes"),
        "Message from 🤖 Maia (@hermes): "
    );
    assert_eq!(
        message_signature("coder", "coder"),
        "Message from 🤖 coder (@coder): "
    );
}

#[test]
fn addressed_body_prefixes_attribution_and_marks_notify_only() {
    let sig = message_signature("hermes", "hermes");
    assert_eq!(
        addressed_body(&sig, true, "hi"),
        "Message from 🤖 hermes (@hermes): hi"
    );
    assert_eq!(
        addressed_body(&sig, false, "hi"),
        "Message from 🤖 hermes (@hermes): [no reply needed] hi"
    );
}
