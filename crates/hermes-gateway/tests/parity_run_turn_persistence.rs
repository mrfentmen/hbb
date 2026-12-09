//! Rust parity coverage for the pinned `gateway/run_turn_persistence` module.
//!
//! Cases are transcribed from the upstream tests that drive this mixin directly:
//! `tests/gateway/test_local_reasoning_projection.py`, `test_streamed_reasoning_trailing.py`,
//! `test_bot_peer_runtime_notices.py`, `test_empty_sentinel_rewrite_copy.py`,
//! `test_submission_row_identity.py`, `test_transient_failure_transcript.py`,
//! `test_agent_error_reply_401_hint.py`, `test_agent_error_reply_local_detail.py`,
//! `test_finite_viewer_final_send.py`, `test_exhaustion_replay_order.py`,
//! `test_api_session_compression_exhaustion.py` and `test_room_allow_silence.py`.
//! Executable verification is deferred to CI (RULES §0.1).

use serde_json::json;

use hermes_gateway::run_turn_persistence::{
    acp_launch, chat_refusal_wording, close_failed_turn_decision, hmwa_add_failed_turn_notice,
    hmwa_agent_error_reply, hmwa_classify_turn_failure, hmwa_compression_exhaustion_reset,
    hmwa_content_policy_error_reply, hmwa_deliver_turn_response, hmwa_failed_turn_notice,
    hmwa_prepend_reasoning, hmwa_reasoning_block, hmwa_runtime_footer_line,
    hmwa_shape_agent_response, hmwa_user_transcript_entry, is_context_overflow_failure_result,
    is_gateway_hidden_reasoning_incomplete_turn, is_intentional_silence_agent_result,
    is_intentional_silence_response, limit_offer_due, normalize_empty_agent_response,
    replay_exhausted_request_allowed, should_clear_resume_pending_after_turn,
    should_ledger_uncertain_final, silence_allowed, status_hint, status_hint_key,
    strip_trailing_silence_marker, usage_window_chat_wording, AdmissionDisplay, AgentErrorContext,
    Platform, ReasoningStyle, ReplayContext, ShapeContext, ShapeSource, UserTranscriptEvent,
    AUTO_RESET_CONTEXT_EXHAUSTED, CONTEXT_OVERFLOW_REPLY, EMPTY_RESPONSE_EXPLANATION,
    FAILED_TURN_NOTICE, GENERIC_FAILED_WITH_HINT, PARTIAL_FAILED_TURN_NOTICE,
    UNEXPECTED_SILENCE_REPLY,
};

fn source(platform: Platform, is_bot: bool) -> ShapeSource {
    ShapeSource { platform, is_bot }
}

fn shape(result: serde_json::Value, source: ShapeSource, ctx: ShapeContext<'_>) -> String {
    hmwa_shape_agent_response(&result, source, ctx).response
}

// test_local_reasoning_projection.py + test_streamed_reasoning_trailing.py
#[test]
fn local_final_never_receives_the_platform_reasoning_block() {
    let result = json!({"last_reasoning": "private chain"});
    // The LOCAL gate is applied by the caller: a local viewer never asks for the block.
    let local_show = hermes_gateway::run_turn_persistence::show_reasoning_for_source(
        Platform::Local,
        false,
        Some(true),
        false,
    );
    let telegram_show = hermes_gateway::run_turn_persistence::show_reasoning_for_source(
        Platform::Telegram,
        false,
        Some(true),
        false,
    );
    let local = hmwa_prepend_reasoning(
        &result,
        "final answer",
        false,
        local_show,
        ReasoningStyle::Code,
    );
    let telegram = hmwa_prepend_reasoning(
        &result,
        "final answer",
        false,
        telegram_show,
        ReasoningStyle::Code,
    );
    assert!(!local_show);
    assert!(telegram_show);
    assert_eq!(local, "final answer");
    assert!(telegram.contains("private chain"));
    assert!(telegram.ends_with("final answer"));
    assert!(telegram.starts_with("💭"));
    assert!(
        !hermes_gateway::run_turn_persistence::show_reasoning_for_source(
            Platform::Mattermost,
            false,
            None,
            true,
        )
    );
    assert!(
        hermes_gateway::run_turn_persistence::show_reasoning_for_source(
            Platform::Telegram,
            false,
            None,
            true,
        )
    );
    assert!(acp_launch(Some("acp")));
    assert!(!acp_launch(None));
}

#[test]
fn no_reasoning_block_when_hidden_or_silent_or_empty() {
    let result = json!({"last_reasoning": "thinking hard about it"});
    assert_eq!(
        hmwa_reasoning_block(
            &result,
            "the answer is 42",
            false,
            false,
            ReasoningStyle::Code
        ),
        ""
    );
    assert_eq!(
        hmwa_reasoning_block(
            &result,
            "the answer is 42",
            true,
            true,
            ReasoningStyle::Code
        ),
        ""
    );
    assert_eq!(
        hmwa_reasoning_block(&result, "", false, true, ReasoningStyle::Code),
        ""
    );
    assert_eq!(
        hmwa_prepend_reasoning(
            &result,
            "the answer is 42",
            false,
            false,
            ReasoningStyle::Code
        ),
        "the answer is 42"
    );
}

#[test]
fn reasoning_collapses_after_fifteen_lines_and_escapes_inner_fences() {
    let long = (1..=17)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let result = json!({"last_reasoning": long});
    let block = hmwa_reasoning_block(&result, "answer", false, true, ReasoningStyle::Code);
    assert!(block.contains("line 15"));
    assert!(!block.contains("line 16"));
    assert!(block.contains("_... (2 more lines)_"));

    let fenced = json!({"last_reasoning": "example ```code``` here"});
    let escaped = hmwa_reasoning_block(&fenced, "answer", false, true, ReasoningStyle::Code);
    assert!(escaped.contains("\\`\\`\\`"));
    assert!(!escaped.contains("\n```code```"));

    let subtext = hmwa_reasoning_block(&result, "answer", false, true, ReasoningStyle::Subtext);
    assert!(subtext.starts_with("-# 💭 Reasoning\n-# line 1"));
    let quoted = hmwa_reasoning_block(&result, "answer", false, true, ReasoningStyle::Blockquote);
    assert!(quoted.starts_with("> 💭 **Reasoning:**\n> line 1"));
}

// gateway/response_filters.py silence markers, as used by _hmwa_shape_agent_response
#[test]
fn silence_markers_are_exact_whole_responses() {
    for marker in [
        "[SILENT]", "SILENT", "NO_REPLY", "NO REPLY", "[静默]", "静默", "[审核]", "审核",
    ] {
        assert!(is_intentional_silence_response(marker), "{marker}");
        assert!(is_intentional_silence_response(&format!("  {marker}  ")));
        assert!(is_intentional_silence_response(&format!("*{marker}*")));
    }
    // Format characters and bracket padding are rendering artifacts of a bracketed marker only;
    // a bare marker does not gain a bracketed form.
    assert!(is_intentional_silence_response("[\u{200b}SILENT]"));
    assert!(is_intentional_silence_response("[  SILENT  ]"));
    assert!(!is_intentional_silence_response("[NO_REPLY]"));
    assert!(!is_intentional_silence_response(""));
    assert!(!is_intentional_silence_response("I said NO_REPLY earlier"));
    assert!(!is_intentional_silence_response("[SILENT] nothing new"));
    assert!(!is_intentional_silence_response(
        "NO_REPLY and more text after this marker"
    ));

    let ok = json!({"final_response": "[SILENT]", "api_calls": 1, "messages": []});
    assert!(is_intentional_silence_agent_result(&ok, "[SILENT]"));
    let failed = json!({"final_response": "[SILENT]", "failed": true});
    assert!(!is_intentional_silence_agent_result(&failed, "[SILENT]"));
    let quiet = json!({"turn_exit_reason": "notification_no_reply"});
    assert!(is_intentional_silence_agent_result(&quiet, ""));
    assert!(!is_intentional_silence_agent_result(&quiet, "an answer"));

    assert_eq!(
        strip_trailing_silence_marker("Here is the answer.\n\nNO_REPLY"),
        "Here is the answer."
    );
    assert_eq!(strip_trailing_silence_marker("NO_REPLY"), "NO_REPLY");
    assert_eq!(
        strip_trailing_silence_marker("answer NO_REPLY here"),
        "answer NO_REPLY here"
    );
}

#[test]
fn silence_allowed_follows_the_turn_kind() {
    let healthy = json!({"completed": true});
    assert!(silence_allowed(
        Some("internal_notification"),
        None,
        false,
        &healthy
    ));
    assert!(silence_allowed(None, Some(false), false, &healthy));
    assert!(!silence_allowed(None, None, false, &healthy));
    assert!(silence_allowed(None, None, true, &healthy));
    assert!(!silence_allowed(None, None, true, &json!({"failed": true})));
    assert!(!silence_allowed(
        None,
        None,
        true,
        &json!({"completed": false})
    ));
}

// test_bot_peer_runtime_notices.py + test_empty_sentinel_rewrite_copy.py
#[test]
fn runtime_failure_copy_is_not_the_reply_to_a_bot_peer() {
    for result in [
        json!({"final_response": "", "interrupted": true, "api_calls": 0, "messages": []}),
        json!({"final_response": "(empty)", "model": "m", "api_calls": 2, "messages": []}),
        json!({"final_response": "", "failed": true, "error": "boom", "api_calls": 1, "messages": []}),
    ] {
        let bot = shape(
            result.clone(),
            source(Platform::Mattermost, true),
            ShapeContext::default(),
        );
        assert_eq!(bot, "");
        let human = shape(
            result,
            source(Platform::Mattermost, false),
            ShapeContext::default(),
        );
        assert!(!human.is_empty());
    }
    let answer = json!({"final_response": "4", "api_calls": 1, "messages": []});
    let outcome = hmwa_shape_agent_response(
        &answer,
        source(Platform::Mattermost, true),
        ShapeContext::default(),
    );
    assert_eq!(
        (outcome.response.as_str(), outcome.intentional_silence),
        ("4", false)
    );

    let silent = json!({"final_response": "[SILENT]", "api_calls": 1, "messages": []});
    let outcome = hmwa_shape_agent_response(
        &silent,
        source(Platform::Mattermost, true),
        ShapeContext {
            reply_expected: Some(true),
            ..Default::default()
        },
    );
    assert!(outcome.intentional_silence);
    assert_ne!(outcome.response, UNEXPECTED_SILENCE_REPLY);

    let human_silent = hmwa_shape_agent_response(
        &silent,
        source(Platform::Telegram, false),
        ShapeContext {
            reply_expected: Some(true),
            ..Default::default()
        },
    );
    assert!(!human_silent.intentional_silence);
    assert_eq!(human_silent.response, UNEXPECTED_SILENCE_REPLY);
}

#[test]
fn empty_sentinel_rewrite_uses_the_shared_explanation_with_the_model_name() {
    let result =
        json!({"final_response": "(empty)", "model": "llama3", "messages": [], "api_calls": 2});
    let outcome = hmwa_shape_agent_response(
        &result,
        source(Platform::Telegram, false),
        ShapeContext::default(),
    );
    assert!(!outcome.intentional_silence);
    assert!(outcome
        .response
        .contains(&EMPTY_RESPONSE_EXPLANATION.replace("{model}", "llama3")));
}

#[test]
fn interrupted_before_start_and_hidden_incomplete_copy() {
    let interrupted =
        json!({"final_response": "", "interrupted": true, "api_calls": 0, "messages": []});
    let reply = normalize_empty_agent_response(&interrupted, "", 0);
    assert!(reply.contains("interrupted before processing started"));

    let sentinel = json!({
        "final_response": "Codex response remained incomplete after 3 continuation attempts",
        "error": "Codex response remained incomplete after 3 continuation attempts",
        "partial": true,
        "api_calls": 2,
    });
    assert!(is_gateway_hidden_reasoning_incomplete_turn(&sentinel));
    assert_eq!(normalize_empty_agent_response(&sentinel, "", 0), "");
}

// test_submission_row_identity.py
#[test]
fn the_admitted_turns_user_row_names_its_submission_id() {
    let bound = AdmissionDisplay {
        message_id: Some("send-2".into()),
        submission_id: Some("send-2".into()),
        title_preview: Some("Notes".into()),
        display_kind: None,
    };
    let admitted = UserTranscriptEvent {
        message_id: Some("send-2".into()),
        message_text: "send-2".into(),
        admission: Some(bound),
        ..Default::default()
    };
    let row = hmwa_user_transcript_entry(&admitted, 0.0);
    let metadata = row.get("display_metadata").unwrap();
    assert_eq!(metadata.get("submission_id").unwrap(), "send-2");
    assert_eq!(metadata.get("title_preview").unwrap(), "Notes");
    assert_eq!(row.get("role").unwrap(), "user");
    assert_eq!(row.get("content").unwrap(), "send-2");

    let stray = UserTranscriptEvent {
        message_id: Some("other".into()),
        message_text: "stray".into(),
        admission: admitted.admission.clone(),
        ..Default::default()
    };
    assert!(hmwa_user_transcript_entry(&stray, 0.0)
        .get("display_metadata")
        .is_none());

    let owned = UserTranscriptEvent {
        persistence_owner: Some("owner".into()),
        persist_user_message: Some("kept".into()),
        persist_user_timestamp: Some(12.5),
        persist_user_display_kind: Some("hidden".into()),
        ..Default::default()
    };
    let row = hmwa_user_transcript_entry(&owned, 0.0);
    assert_eq!(row.get("content").unwrap(), "kept");
    assert_eq!(row.get("timestamp").unwrap(), &json!(12.5));
    assert_eq!(row.get("display_kind").unwrap(), "hidden");
    assert_eq!(
        row["display_metadata"].get("gateway_input_owner").unwrap(),
        "owner"
    );
}

// test_transient_failure_transcript.py + _hmwa_failed_turn_notice
#[test]
fn transient_failures_persist_the_user_turn_but_context_overflow_does_not() {
    let overflow = json!({
        "failed": true,
        "compression_exhausted": true,
        "error": "Request payload too large: max compression attempts reached.",
    });
    assert!(is_context_overflow_failure_result(&overflow, 100));
    assert!(hmwa_classify_turn_failure(&overflow, 100).is_context_overflow_failure);

    for error in [
        "API call failed after 3 retries: 429 Too Many Requests — rate limit exceeded",
        "ReadTimeout: HTTPSConnectionPool(host='api.z.ai'): Read timed out.",
    ] {
        let transient = json!({"failed": true, "error": error});
        let class = hmwa_classify_turn_failure(&transient, 10);
        assert!(class.agent_failed_early);
        assert!(!class.is_context_overflow_failure);
    }

    let success = json!({
        "final_response": "Hello!",
        "messages": [{"role": "assistant", "content": "Hello!"}],
    });
    let class = hmwa_classify_turn_failure(&success, 10);
    assert!(!class.agent_failed_early && !class.is_context_overflow_failure);

    // A named 400 on a long session is not an overflow; the same text unstamped keeps the legacy guess.
    let reason = "content_policy_blocked";
    let error = "HTTP 400: {\"error\": {\"message\": \"Content Exists Risk\"}}";
    let stamped = json!({
        "failed": true, "error": error, "failure_reason": reason, "failure_retryable": false,
    });
    let long_history = 407;
    let class = hmwa_classify_turn_failure(&stamped, long_history);
    assert!(class.agent_failed_early && !class.is_context_overflow_failure);
    let unstamped = json!({"failed": true, "error": error});
    assert!(hmwa_classify_turn_failure(&unstamped, long_history).is_context_overflow_failure);

    for (reason, overflow) in [
        (Some("format_error"), true),
        (Some("unknown"), true),
        (None, true),
        (Some("rate_limit"), false),
    ] {
        let result = json!({
            "failed": true,
            "error": "HTTP 400: too many tokens, reduce the length",
            "failure_reason": reason,
        });
        assert_eq!(is_context_overflow_failure_result(&result, 3), overflow);
    }

    let plain = json!({"failed": true, "messages": [{"role": "user", "content": "x"}]});
    assert_eq!(hmwa_failed_turn_notice(&plain), FAILED_TURN_NOTICE);
    let acted = json!({
        "failed": true,
        "messages": [
            {"role": "user", "content": "x"},
            {"role": "assistant", "tool_calls": [{"id": "1"}]},
            {"role": "tool", "content": "done"},
        ],
    });
    assert_eq!(hmwa_failed_turn_notice(&acted), PARTIAL_FAILED_TURN_NOTICE);
    assert!(close_failed_turn_decision(Some("user")));
    assert!(close_failed_turn_decision(Some("tool")));
    assert!(!close_failed_turn_decision(Some("assistant")));
    assert!(!close_failed_turn_decision(None));
}

#[test]
fn failed_turn_notice_appends_without_replacing_model_text() {
    assert_eq!(hmwa_add_failed_turn_notice(None, "notice"), "notice");
    assert_eq!(hmwa_add_failed_turn_notice(Some("  "), "notice"), "notice");
    assert_eq!(
        hmwa_add_failed_turn_notice(Some("  model text  "), "notice"),
        "model text\n\nnotice"
    );
}

// test_agent_error_reply_401_hint.py + test_agent_error_reply_local_detail.py
#[test]
fn error_reply_names_the_provider_and_keeps_local_detail_only() {
    let ctx = AgentErrorContext {
        status_code: Some(401),
        relogin_command: Some("`hermes -p codex auth add openai-codex --type oauth`"),
        error_message: "HTTP 401: token_revoked",
        error_type_name: "RuntimeError",
        ..Default::default()
    };
    let reply = hmwa_agent_error_reply(&ctx).unwrap();
    assert!(reply.reply.contains("/login"));
    assert!(reply
        .reply
        .contains("`hermes -p codex auth add openai-codex --type oauth`"));
    assert!(!reply.reply.contains("{relogin}"));

    let unknown = AgentErrorContext {
        status_code: Some(401),
        relogin_command: Some("`hermes -p codex auth add <provider>`"),
        ..Default::default()
    };
    assert!(hmwa_agent_error_reply(&unknown)
        .unwrap()
        .reply
        .contains("`hermes -p codex auth add <provider>`"));

    let local = AgentErrorContext {
        is_local: true,
        error_type_name: "ImportError",
        error_message:
            "The 'anthropic' package is required for the Anthropic provider: restart Hermes",
        ..Default::default()
    };
    let reply = hmwa_agent_error_reply(&local).unwrap();
    assert_eq!(
        reply.error_detail.as_deref(),
        Some("ImportError: The 'anthropic' package is required for the Anthropic provider: restart Hermes")
    );
    let chat = AgentErrorContext {
        is_local: false,
        ..local.clone()
    };
    let reply = hmwa_agent_error_reply(&chat).unwrap();
    assert!(reply.error_detail.is_none());
    assert!(!reply.reply.contains("ImportError"));

    let bot = AgentErrorContext {
        is_bot: true,
        ..local.clone()
    };
    assert!(hmwa_agent_error_reply(&bot).is_none());
}

#[test]
fn status_hints_cover_the_documented_http_statuses() {
    assert_eq!(status_hint_key(401), Some("gateway.errors.hint_auth"));
    assert_eq!(status_hint_key(402), Some("gateway.errors.hint_quota"));
    assert_eq!(status_hint_key(529), Some("gateway.errors.hint_overloaded"));
    assert_eq!(status_hint_key(400), None);

    let rate_limited = AgentErrorContext {
        status_code: Some(429),
        usage_limit_reached: false,
        ..Default::default()
    };
    assert!(status_hint(&rate_limited).contains("rate-limited"));
    let usage = AgentErrorContext {
        status_code: Some(429),
        usage_limit_reached: true,
        resets_in_seconds: Some(7200.0),
        ..Default::default()
    };
    assert!(status_hint(&usage).contains("~2h"));
    let usage = AgentErrorContext {
        status_code: Some(429),
        usage_limit_reached: true,
        resets_in_seconds: None,
        ..Default::default()
    };
    assert!(status_hint(&usage).contains("usage limit has been reached"));
    let rejected = AgentErrorContext {
        status_code: Some(400),
        ..Default::default()
    };
    assert!(status_hint(&rejected).contains("rejected the request"));
}

#[test]
fn refusal_copy_keeps_the_shared_next_steps() {
    let copy = hmwa_content_policy_error_reply("OpenRouter", "Content Exists Risk");
    assert!(copy.starts_with("⚠️ OpenRouter's safety filter refused this request"));
    assert!(copy.contains("switching models with /model can also help"));
    assert!(copy.contains("Provider said: Content Exists Risk"));
}

// test_finite_viewer_final_send.py + test_streamed_media_notify_metadata.py
#[test]
fn runtime_footer_is_absent_on_finite_or_bot_turns() {
    assert_eq!(
        hmwa_runtime_footer_line(true, true, || Some("FOOTER".into())),
        ""
    );
    assert_eq!(
        hmwa_runtime_footer_line(false, false, || Some("FOOTER".into())),
        ""
    );
    assert_eq!(
        hmwa_runtime_footer_line(false, true, || Some("— model · 3s".into())),
        "— model · 3s"
    );
    assert_eq!(hmwa_runtime_footer_line(false, true, || None), "");
}

#[test]
fn streamed_final_delivery_and_limit_offer_decisions() {
    // diagnostic wake, intentional silence and already-streamed finals keep the body from being sent twice
    assert_eq!(
        hmwa_deliver_turn_response(true, false, false, false, "answer"),
        None
    );
    assert_eq!(
        hmwa_deliver_turn_response(false, false, true, false, "answer"),
        None
    );
    assert_eq!(
        hmwa_deliver_turn_response(false, false, false, false, "answer").as_deref(),
        Some("answer")
    );
    assert_eq!(
        hmwa_deliver_turn_response(false, true, false, false, "answer").as_deref(),
        Some("")
    );
    assert!(limit_offer_due(true, false, false, true));
    assert!(!limit_offer_due(false, false, false, true));
    assert!(!limit_offer_due(true, false, true, true));

    assert!(should_ledger_uncertain_final(true, "answer", true));
    assert!(!should_ledger_uncertain_final(false, "answer", true));
    assert!(!should_ledger_uncertain_final(true, "", true));
}

// test_exhaustion_replay_order.py + test_api_session_compression_exhaustion.py
#[test]
fn compression_exhaustion_keeps_api_sessions_and_resets_chat_sessions() {
    let exhausted = json!({"compression_exhausted": true, "failed": true});
    let (kept, decision) = hmwa_compression_exhaustion_reset(
        &exhausted,
        Platform::ApiServer,
        false,
        true,
        false,
        "copy",
    );
    assert_eq!(kept, "copy");
    assert!(!decision.rotate_session);
    assert!(decision.append_guidance.is_none());

    let (guided, decision) = hmwa_compression_exhaustion_reset(
        &exhausted,
        Platform::Telegram,
        true,
        true,
        false,
        "copy",
    );
    assert!(guided.contains("copy"));
    assert_eq!(
        decision.append_guidance.as_deref(),
        Some(CONTEXT_OVERFLOW_REPLY)
    );
    assert!(!decision.rotate_session);

    let (reset, decision) = hmwa_compression_exhaustion_reset(
        &exhausted,
        Platform::Telegram,
        false,
        true,
        false,
        "copy",
    );
    assert!(reset.contains(AUTO_RESET_CONTEXT_EXHAUSTED));
    assert!(decision.rotate_session);
    assert!(decision.append_auto_reset_notice);

    let (deferred, decision) =
        hmwa_compression_exhaustion_reset(&exhausted, Platform::Local, false, true, true, "copy");
    assert!(deferred.contains(AUTO_RESET_CONTEXT_EXHAUSTED));
    assert!(decision.defer_reset);
    assert!(!decision.rotate_session);

    let held = json!({"compression_deferred": true});
    let (same, decision) =
        hmwa_compression_exhaustion_reset(&held, Platform::Telegram, false, true, false, "copy");
    assert_eq!(same, "copy");
    assert_eq!(decision, Default::default());
}

#[test]
fn exhausted_request_replays_once_and_only_for_a_known_turn() {
    let messages = [json!({"role": "user", "content": "work"})];
    let allowed = ReplayContext {
        message_count: 2,
        new_messages: &messages,
        adapter_has_pending: true,
        ..Default::default()
    };
    assert!(replay_exhausted_request_allowed(&allowed));

    assert!(!replay_exhausted_request_allowed(&ReplayContext {
        event_internal: true,
        ..allowed.clone()
    }));
    assert!(!replay_exhausted_request_allowed(&ReplayContext {
        already_sent: true,
        ..allowed.clone()
    }));
    assert!(!replay_exhausted_request_allowed(&ReplayContext {
        has_event_audio: true,
        ..allowed.clone()
    }));
    assert!(!replay_exhausted_request_allowed(&ReplayContext {
        executing_admission: true,
        adapter_drains_after: false,
        ..allowed.clone()
    }));
    assert!(!replay_exhausted_request_allowed(&ReplayContext {
        fresh_has_pending_input: true,
        ..allowed.clone()
    }));
    assert!(!replay_exhausted_request_allowed(&ReplayContext {
        replay_identity_matches: true,
        ..allowed.clone()
    }));
    assert!(!replay_exhausted_request_allowed(&ReplayContext {
        offset: 3,
        message_count: 2,
        new_messages: &[],
        ..allowed.clone()
    }));
    let with_tools = [json!({"role": "tool", "content": "done"})];
    assert!(!replay_exhausted_request_allowed(&ReplayContext {
        new_messages: &with_tools,
        ..allowed
    }));
}

// test_room_allow_silence.py + session-identity propagation
#[test]
fn room_silence_and_session_rotation_are_identity_guarded() {
    let silent = json!({"final_response": "[SILENT]", "api_calls": 1, "messages": []});
    let allowed = hmwa_shape_agent_response(
        &silent,
        source(Platform::Telegram, false),
        ShapeContext {
            allow_silence: true,
            reply_expected: None,
            ..Default::default()
        },
    );
    assert!(allowed.intentional_silence);
    // Shaping keeps the marker; the delivery seam suppresses it.
    assert_eq!(allowed.response, "[SILENT]");
    assert_eq!(
        hmwa_deliver_turn_response(false, true, false, false, &allowed.response).as_deref(),
        Some("")
    );

    let rotated = json!({
        "final_response": "answer",
        "messages": [],
        "session_id": "new-id",
    });
    let ctx = ShapeContext {
        session_key: Some("route"),
        session_id: "old-id",
        run_start_session_id: Some("old-id"),
        ..Default::default()
    };
    let outcome = hmwa_shape_agent_response(&rotated, source(Platform::Telegram, false), ctx);
    assert_eq!(outcome.rotated_session_id.as_deref(), Some("new-id"));
    assert!(outcome.clear_resume_pending);

    let moved = ShapeContext {
        session_key: Some("route"),
        session_id: "other-id",
        run_start_session_id: Some("old-id"),
        ..Default::default()
    };
    let outcome = hmwa_shape_agent_response(&rotated, source(Platform::Telegram, false), moved);
    assert_eq!(outcome.rotated_session_id, None);

    let incomplete = json!({"partial": true, "interrupted": true});
    assert!(!should_clear_resume_pending_after_turn(&incomplete));
}

#[test]
fn usage_window_refusal_points_at_the_portal() {
    let result = json!({
        "usage_window_message": "add credits in /billing topup to continue",
        "final_response": "add credits in /billing topup to continue",
    });
    assert_eq!(
        usage_window_chat_wording(&result, "add credits in /billing topup to continue"),
        "add credits in the Portal to continue"
    );
    assert_eq!(
        usage_window_chat_wording(&json!({}), "unchanged"),
        "unchanged"
    );
    assert_eq!(
        chat_refusal_wording("turn on Keep going in /billing topup"),
        "turn on Keep going in the Portal"
    );
}

#[test]
fn failure_copy_constants_stay_exact() {
    assert_eq!(
        FAILED_TURN_NOTICE,
        "Your request was not processed. Send it again if you still want me to carry it out."
    );
    assert_eq!(
        PARTIAL_FAILED_TURN_NOTICE,
        "This turn did not complete. Some actions may already have run; verify their effects before resending."
    );
    assert!(GENERIC_FAILED_WITH_HINT.contains("{hint}"));
}
