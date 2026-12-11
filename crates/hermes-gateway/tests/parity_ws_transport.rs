//! Parity tests for `gateway.relay.ws_transport` @ a6d60ed.
//!
//! Upstream: `tests/gateway/relay/test_ws_transport.py` and
//! `test_ws_transport_hardening.py`. The socket, token, manifest and handlers
//! are caller seams; every wire shape, gate and state transition below comes
//! from the ported module. Executable check deferred to CI (RULES §0.1).

use std::collections::BTreeMap;

use hermes_gateway::relay::ws_transport::{
    close_code_of, close_reason_of, credentials_missing_message, disconnect_drain_grace_s,
    env_disconnect_budget_s, event_from_wire, forget_credentials_refusal,
    media_filenames_from_wire, media_types_from_wire, passthrough_from_wire, render_relay_context,
    ws_dial_url, CloseDisposition, CloseError, CloseFrame, DormantDecision, MessageType,
    RelayTransportState, TransportError, TransportOptions, DISCONNECT_DRAIN_GRACE_S,
    RELAY_EXPIRED_CLOSE_REASON, TEARDOWN_AWAIT_TIMEOUT_S,
};
use serde_json::{json, Value};

fn options() -> TransportOptions {
    TransportOptions::new("discord", "appShared")
}

fn state() -> RelayTransportState {
    RelayTransportState::new("ws://unused", options())
}

fn close(code: i64, reason: &str) -> CloseError {
    CloseError {
        rcvd: Some(CloseFrame {
            code: Some(code),
            reason: Some(reason.to_owned()),
        }),
        ..Default::default()
    }
}

fn descriptor_frame(platform: &str) -> Value {
    json!({
        "type": "descriptor",
        "descriptor": {
            "contract_version": 1,
            "platform": platform,
            "label": "Discord",
            "max_message_length": 2000,
            "supports_draft_streaming": false,
            "supports_edit": true,
            "supports_threads": true,
            "markdown_dialect": "discord",
            "len_unit": "chars"
        }
    })
}

#[test]
fn dial_url_is_normalized_idempotently() {
    assert_eq!(
        ws_dial_url("https://relay.example/"),
        "wss://relay.example/relay"
    );
    assert_eq!(
        ws_dial_url("http://relay.example/relay"),
        "ws://relay.example/relay"
    );
    assert_eq!(
        ws_dial_url(" wss://relay.example/relay "),
        "wss://relay.example/relay"
    );
    assert_eq!(ws_dial_url(""), "/relay");
}

#[test]
fn drain_grace_reserves_three_teardown_awaits_and_a_margin() {
    assert_eq!(disconnect_drain_grace_s(Some(5.0)), 1.5);
    assert_eq!(disconnect_drain_grace_s(Some(3.0)), 0.0);
    assert_eq!(
        disconnect_drain_grace_s(Some(60.0)),
        DISCONNECT_DRAIN_GRACE_S
    );
    assert_eq!(3.0 * TEARDOWN_AWAIT_TIMEOUT_S + 0.5, 3.5);
}

#[test]
fn disconnect_budget_env_is_trimmed_clamped_and_falls_back() {
    std::env::set_var("HERMES_GATEWAY_ADAPTER_DISCONNECT_TIMEOUT", "  2.5  ");
    assert_eq!(env_disconnect_budget_s(), 2.5);
    std::env::set_var("HERMES_GATEWAY_ADAPTER_DISCONNECT_TIMEOUT", "-4");
    assert_eq!(env_disconnect_budget_s(), 0.0);
    std::env::set_var("HERMES_GATEWAY_ADAPTER_DISCONNECT_TIMEOUT", "garbage");
    assert_eq!(env_disconnect_budget_s(), 5.0);
    std::env::remove_var("HERMES_GATEWAY_ADAPTER_DISCONNECT_TIMEOUT");
}

#[test]
fn close_code_and_reason_prefer_received_frame() {
    let error = CloseError {
        rcvd: Some(CloseFrame {
            code: Some(4401),
            reason: Some("expired".to_owned()),
        }),
        sent: Some(CloseFrame {
            code: Some(1000),
            reason: Some("sent".to_owned()),
        }),
        code: Some(1006),
        reason: Some("deprecated".to_owned()),
    };
    assert_eq!(close_code_of(&error), Some(4401));
    assert_eq!(close_reason_of(&error), Some("expired"));
    assert_eq!(close_code_of(&CloseError::default()), None);
}

#[test]
fn relay_context_is_oldest_first_and_never_raises_on_bad_items() {
    let raw = json!([
        {"text": "first", "source": {"user_name": "alice"}},
        "not an object",
        {"text": "second", "source": {"user_id": "u2"}},
        {"text": "", "source": {"user_name": "ignored"}},
        {"text": "third", "source": "bad"}
    ]);
    assert_eq!(
        render_relay_context(Some(&raw)).as_deref(),
        Some("[Recent channel messages]\nalice: first\nu2: second\nthird")
    );
    assert_eq!(render_relay_context(Some(&json!([]))), None);
    assert_eq!(render_relay_context(Some(&json!("bad"))), None);
    assert_eq!(render_relay_context(None), None);
}

#[test]
fn media_fields_are_aligned_by_url_not_position() {
    let raw = json!({
        "media_urls": ["u1", "missing", "u2"],
        "media": [
            {"url": "u2", "mime": "image/png", "filename": "C:\\tmp\\..\\photo.png"},
            {"url": "u1", "mime": "text/plain", "filename": "notes.txt"}
        ]
    })
    .as_object()
    .unwrap()
    .clone();
    assert_eq!(
        media_types_from_wire(&raw),
        vec!["text/plain", "", "image/png"]
    );
    assert_eq!(
        media_filenames_from_wire(&raw),
        vec!["notes.txt", "", "photo.png"]
    );
    assert!(media_types_from_wire(&json!({}).as_object().unwrap().clone()).is_empty());
}

#[test]
fn inbound_wire_only_exposes_platform_names_and_trusted_relay_flag() {
    let raw = json!({
        "text": "hello",
        "message_type": "made-up",
        "source": {
            "platform": "not-a-platform",
            "chat_id": "chan1",
            "chat_type": "group",
            "scope_id": "guildA",
            "user_display_name": "Display",
            "user_name": "raw",
            "profile": "secondary"
        },
        "media_urls": ["u1"],
        "media": [{"url": "u1", "mime": "image/png", "filename": "pic.png"}],
        "prompt_response": {"approved": true},
        "reply_to": {"text": "earlier", "author": "bob", "is_own": true}
    })
    .as_object()
    .unwrap()
    .clone();
    let mut commands = BTreeMap::new();
    commands.insert("compact".to_owned(), "/compress".to_owned());

    let event = event_from_wire(&raw, &commands);

    assert_eq!(event.source.platform, "relay");
    assert_eq!(event.source.scope_id.as_deref(), Some("guildA"));
    assert_eq!(event.source.user_name.as_deref(), Some("Display"));
    assert_eq!(event.source.profile.as_deref(), Some("secondary"));
    assert!(event.source.delivered_via_upstream_relay);
    assert_eq!(event.message_type, MessageType::Text);
    assert_eq!(event.media_types, vec!["image/png"]);
    assert_eq!(event.media_filenames, vec!["pic.png"]);
    assert_eq!(event.reply_to_text.as_deref(), Some("earlier"));
    assert!(event.reply_to_is_own_message);
    assert_eq!(
        event.prompt_response.as_ref().unwrap()["approved"],
        json!(true)
    );
}

#[test]
fn slack_parent_command_is_normalized_at_the_wire_boundary() {
    let raw = json!({"text": "/hermes compact now", "source": {"platform": "slack"}})
        .as_object()
        .unwrap()
        .clone();
    let mut commands = BTreeMap::new();
    commands.insert("compact".to_owned(), "/compress".to_owned());
    let event = event_from_wire(&raw, &commands);
    assert_eq!(event.text, "/compress now");
    assert_eq!(event.message_type, MessageType::Command);

    let bare = json!({"text": "/hermes", "source": {"platform": "slack"}})
        .as_object()
        .unwrap()
        .clone();
    assert_eq!(event_from_wire(&bare, &commands).text, "/help");
}

#[test]
fn passthrough_keeps_header_order_and_decodes_body() {
    let raw = json!({
        "platform": "discord", "botId": "bot-1", "method": "POST", "path": "/interactions",
        "headers": [["x-a", "1"], ["x-b", "2"]],
        "bodyB64": "aGVsbG8=",
        "profile": "secondary"
    })
    .as_object()
    .unwrap()
    .clone();
    let forward = passthrough_from_wire(&raw);
    assert_eq!(forward.body, b"hello");
    assert_eq!(
        forward.headers,
        vec![
            ("x-a".to_owned(), "1".to_owned()),
            ("x-b".to_owned(), "2".to_owned())
        ]
    );
    assert_eq!(forward.profile.as_deref(), Some("secondary"));

    let broken = json!({"bodyB64": "!!!"}).as_object().unwrap().clone();
    assert!(passthrough_from_wire(&broken).body.is_empty());
}

#[test]
fn hello_is_sent_once_per_fronted_identity() {
    let mut options = options();
    options.identities = vec![
        ("discord".to_owned(), "bot-1".to_owned()),
        ("telegram".to_owned(), "bot-2".to_owned()),
    ];
    options.command_manifest = Some(json!([{"name": "compress"}]));
    let transport = RelayTransportState::new("http://unused", options);
    let hellos = transport.hello_frames();
    assert_eq!(hellos.len(), 2);
    assert_eq!(hellos[0]["platform"], json!("discord"));
    assert_eq!(hellos[0]["botId"], json!("bot-1"));
    assert_eq!(hellos[0]["command_manifest"], json!([{"name": "compress"}]));
    assert_eq!(hellos[1]["botId"], json!("bot-2"));
    assert!(hellos[1].get("command_manifest").is_none());
}

#[test]
fn begin_dial_bumps_generation_and_marks_the_fresh_token_retry() {
    let mut transport = state();
    transport.handshake_succeeded = true;
    transport.auth_retry_pending = true;
    assert!(transport.begin_dial(false, false).is_ok());
    assert_eq!(transport.dial_generation, 1);
    assert_eq!(transport.auth_retry_generation, Some(1));
    assert!(!transport.auth_retry_pending);
    assert!(transport.dialed_without_credentials);

    forget_credentials_refusal(&transport.url);
    transport.handshake_succeeded = false;
    assert_eq!(
        transport.begin_dial(false, true),
        Err(TransportError::CredentialsMissing)
    );
}

#[test]
fn handshake_before_connect_and_without_descriptor_have_distinct_errors() {
    let transport = state();
    assert_eq!(
        transport.handshake(),
        Err(TransportError::HandshakeBeforeConnect)
    );
    let mut dialed = state();
    assert!(dialed.begin_dial(true, false).is_ok());
    assert_eq!(dialed.handshake(), Err(TransportError::HandshakeTimeout));
    assert_eq!(
        dialed.dial_finished_with_dead_reader(),
        Err(TransportError::ReaderGoneDuringHello)
    );
    dialed.connected = true;
    assert!(dialed.dial_finished_with_dead_reader().is_ok());
    assert!(matches!(
        dialed.handle_frame(&descriptor_frame("discord").to_string()),
        hermes_gateway::relay::ws_transport::FrameAction::Descriptor(_)
    ));
    assert_eq!(dialed.handshake().unwrap().max_message_length, 2000);
}

#[test]
fn outbound_frame_carries_matching_platform_and_bot_id() {
    let mut transport = state();
    transport.connected = true;
    let frame = transport
        .begin_outbound(&json!({"op": "send_message"}), Some("discord"), "rid-1")
        .unwrap();
    assert_eq!(frame["type"], json!("outbound"));
    assert_eq!(frame["requestId"], json!("rid-1"));
    assert_eq!(frame["platform"], json!("discord"));
    assert_eq!(frame["botId"], json!("appShared"));
    assert_eq!(transport.pending.get("rid-1").unwrap(), "send_message");

    let untagged = transport
        .begin_outbound(&json!({"op": "typing"}), Some("telegram"), "rid-2")
        .unwrap();
    assert!(untagged.get("botId").is_none());
    assert_eq!(
        RelayTransportState::inbound_ack_frame("buf-1")["bufferId"],
        json!("buf-1")
    );
}

#[test]
fn outbound_fail_fast_paths_never_register_a_pending_request() {
    let mut transport = state();
    assert_eq!(
        transport.begin_outbound(&json!({"op": "send"}), None, "rid"),
        Err(hermes_gateway::relay::ws_transport::OutboundResult {
            success: false,
            error: "relay transport not connected".to_owned(),
            ambiguous: false,
        })
    );
    transport.connected = true;
    transport.closing = true;
    let failure = transport
        .begin_outbound(&json!({"op": "send"}), None, "rid")
        .unwrap_err();
    assert_eq!(failure.error, "relay transport closed");
    assert!(!failure.ambiguous);
    assert!(transport.pending.is_empty());
}

#[test]
fn outbound_timeout_and_write_failure_have_different_ambiguity() {
    let mut transport = state();
    transport.connected = true;
    transport
        .begin_outbound(&json!({"op": "send_message"}), None, "rid-1")
        .unwrap();
    let timed_out = transport.outbound_timed_out("rid-1");
    assert!(!timed_out.success && timed_out.ambiguous);
    assert_eq!(timed_out.error, "relay outbound timed out");

    transport
        .begin_outbound(&json!({"op": "send_message"}), None, "rid-2")
        .unwrap();
    let failed_write = transport.outbound_send_failed("rid-2", false, "socket closed");
    assert!(!failed_write.ambiguous);
    assert!(failed_write.error.contains("relay send failed"));

    transport
        .begin_outbound(&json!({"op": "send_message"}), None, "rid-3")
        .unwrap();
    let failed_ack = transport.outbound_send_failed("rid-3", true, "socket closed");
    assert!(failed_ack.ambiguous);
    assert!(transport.pending.is_empty());
}

#[test]
fn reader_exit_settles_send_media_as_ambiguous_but_disconnect_does_not() {
    let mut transport = state();
    transport.connected = true;
    transport
        .begin_outbound(&json!({"op": "send_message"}), None, "rid-1")
        .unwrap();
    transport
        .begin_outbound(&json!({"op": "send_media"}), None, "rid-2")
        .unwrap();
    let results = transport.fail_pending_on_reader_exit();
    assert_eq!(results.len(), 2);
    assert!(!results[0].ambiguous && results[1].ambiguous);
    assert_eq!(results[0].error, "relay transport connection lost");
    assert!(transport.pending.is_empty());

    transport.connected = true;
    transport
        .begin_outbound(&json!({"op": "send_media"}), None, "rid-3")
        .unwrap();
    let results = transport.disconnect(Some(0.0));
    assert_eq!(results.len(), 1);
    assert!(!results[0].ambiguous);
    assert_eq!(results[0].error, "relay transport closed");
    assert!(transport.closing);
}

#[test]
fn outbound_result_correlates_by_request_id_only() {
    let mut transport = state();
    transport.connected = true;
    transport
        .begin_outbound(&json!({"op": "send"}), None, "rid-1")
        .unwrap();
    let frame =
        json!({"type": "outbound_result", "requestId": "rid-1", "result": {"success": true}})
            .as_object()
            .unwrap()
            .clone();
    assert_eq!(
        transport.on_outbound_result(&frame),
        Some(("rid-1".to_owned(), json!({"success": true})))
    );
    assert!(transport.pending.is_empty());
    assert_eq!(transport.on_outbound_result(&frame), None);
}

#[test]
fn descriptor_is_first_writer_wins_per_generation() {
    let mut transport = state();
    transport.begin_dial(true, false).unwrap();
    let first = transport.handle_frame(&descriptor_frame("discord").to_string());
    let second = transport.handle_frame(&descriptor_frame("telegram").to_string());
    match (first, second) {
        (
            hermes_gateway::relay::ws_transport::FrameAction::Descriptor(primary),
            hermes_gateway::relay::ws_transport::FrameAction::Descriptor(extra),
        ) => {
            assert_eq!(primary.platform, "discord");
            assert_eq!(extra.platform, "telegram");
        }
        other => panic!("expected two descriptors, got {other:?}"),
    }
    assert_eq!(transport.descriptor.as_ref().unwrap().platform, "discord");
    assert_eq!(
        transport
            .descriptor_for_platform("telegram")
            .unwrap()
            .platform,
        "telegram"
    );
    assert!(transport.handshake_succeeded);
}

#[test]
fn malformed_and_gateway_to_connector_frames_are_ignored() {
    let mut transport = state();
    assert_eq!(
        transport.handle_frame("not json"),
        hermes_gateway::relay::ws_transport::FrameAction::Malformed
    );
    assert_eq!(
        transport.handle_frame(&json!({"type": "hello"}).to_string()),
        hermes_gateway::relay::ws_transport::FrameAction::Ignored
    );
}

#[test]
fn idle_and_dormant_gates_refuse_to_close_without_an_ack() {
    let mut transport = state();
    assert!(transport.begin_go_idle().is_none());
    assert_eq!(transport.go_dormant(true), DormantDecision::NotConnected);

    transport.connected = true;
    transport.begin_go_idle().unwrap();
    assert_eq!(transport.go_dormant(false), DormantDecision::StayConnected);
    assert_eq!(transport.go_dormant(true), DormantDecision::Close);
    assert!(transport.dormant);
}

#[test]
fn expired_4401_never_latches_a_revocation() {
    let mut transport = state();
    transport.handshake_succeeded = true;
    assert_eq!(
        transport.classify_close(&close(4401, RELAY_EXPIRED_CLOSE_REASON)),
        CloseDisposition::ExpiredToken
    );
    assert!(!transport.auth_revoked);
    assert!(!transport.auth_retry_pending);
    assert!(!transport.latch_if_fresh_token_refused(&close(4401, RELAY_EXPIRED_CLOSE_REASON)));
}

#[test]
fn provisional_4401_then_fresh_generation_4401_latches_revocation() {
    let mut transport = state();
    transport.handshake_succeeded = true;
    assert_eq!(
        transport.classify_close(&close(4401, "unauthorized")),
        CloseDisposition::FreshTokenRetry
    );
    assert!(transport.auth_retry_pending);
    transport.begin_dial(true, false).unwrap();
    assert_eq!(
        transport.auth_retry_generation,
        Some(transport.dial_generation)
    );

    assert_eq!(
        transport.classify_close(&close(4401, "unauthorized")),
        CloseDisposition::AuthRevoked
    );
    assert!(transport.auth_revoked);
    assert_eq!(
        transport.classify_close(&close(1006, "lost")),
        CloseDisposition::Terminal
    );
}

#[test]
fn fresh_token_marker_survives_a_network_failure() {
    let mut transport = state();
    transport.auth_retry_pending = true;
    assert!(!transport.latch_if_fresh_token_refused(&close(1006, "network blip")));
    assert!(transport.auth_retry_pending);
    assert!(transport.latch_if_fresh_token_refused(&close(4401, "unauthorized")));
    assert!(transport.auth_revoked);
    assert!(!transport.auth_retry_pending);
}

#[test]
fn pre_handshake_4401_without_credentials_is_remembered_and_forgettable() {
    let mut transport = RelayTransportState::new("ws://credentials-case", options());
    transport.dialed_without_credentials = true;
    assert_eq!(
        transport.classify_close(&close(4401, "unauthorized")),
        CloseDisposition::CredentialsRequired
    );
    assert!(hermes_gateway::relay::ws_transport::credentials_required(
        &transport.url
    ));
    assert!(credentials_missing_message(Some("provision refused")).contains("provision refused"));
    forget_credentials_refusal(&transport.url);
    assert!(!hermes_gateway::relay::ws_transport::credentials_required(
        &transport.url
    ));
}

#[test]
fn redial_hold_is_bounded_and_backoff_is_capped() {
    let mut transport = state();
    transport.hold_redial();
    assert!(transport.redial_hold_elapsed(0.1));
    assert!(!transport.redial_hold_elapsed(60.0));
    assert!(!transport.redial_held);
    transport.hold_redial();
    transport.release_redial();
    assert!(!transport.redial_held);
    assert_eq!(
        RelayTransportState::reconnect_backoff(1.0, 30.0, false),
        2.0
    );
    assert_eq!(
        RelayTransportState::reconnect_backoff(30.0, 30.0, false),
        30.0
    );
    assert_eq!(RelayTransportState::reconnect_backoff(0.0, 30.0, true), 2.0);
}
