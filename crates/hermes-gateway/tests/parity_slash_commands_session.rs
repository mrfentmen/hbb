//! Parity tests for `gateway/slash_commands_session.py` @ a6d60ed and the
//! pure helpers it calls (`slash_commands_branch_thread.py`, `session_listing.py`,
//! `conversation_compression_manual.py`, `partial_compress.py`, `session_export.py`).
//!
//! Cases are derived from the pinned upstream tests:
//! `test_reset_paused_queue_discard_command.py` (platform discard command),
//! `test_session_admission_readers.py` (paused followers),
//! `test_resume_dm_topic_scope.py` and `test_resume_command.py` (origin guards,
//! listing and counts), `test_compress_command.py` (preview and reply lines).
//! No network, provider, agent or database is used: every input is a frozen
//! value the real handler reads. Executable check deferred to CI (RULES §0.1).

use hermes_gateway::slash_commands_session::{
    branch_dest_source, branch_reply, branch_session_id, branch_thread_parent, compress_failed,
    compress_preview_reply, count_paused_followers, discard_command_for, discard_done,
    format_gateway_session_listing, format_thread_ref, is_shared_session_source, lost_turn_ids,
    manual_compression_reply_lines, normalize_save_format, parse_branch_args, parse_compress_args,
    parse_resume_args, parse_save_args, partial_split_counts, paused_left_notice,
    persisted_row_proves_owner, private_topic_lanes_of_one_chat, reset_reply, reset_title_plan,
    resume_caller_is_admin, resume_listing_title, resume_pick, resume_reply, resume_row_visible,
    resume_target_allowed, retry_unsafe, row_is_shared_session, same_dm_origin, same_matrix_room,
    same_non_dm_origin, same_origin_chat, save_filename, telegram_private_chat_owner,
    title_current_reply, title_error_reply, title_set_reply, topic_action, topic_bound_status,
    topic_capability_block, undo_count, undo_invalid_count, undo_preview, undo_removed,
    user_message_count, AdmissionRow, BranchReply, ChatMessage, CompressSummary, CompressorState,
    DISCARD_NOTHING, DISCORD, HISTORY_UNREADABLE, MATRIX, MIN_COMPRESS_MESSAGES, RETRY_NO_PREVIOUS,
    SAVE_USAGE, TELEGRAM, TITLE_EMPTY_AFTER_CLEAN, TOPIC_RESTORE_NEEDS_TOPIC,
    TOPIC_TOPICS_DISABLED, TOPIC_USER_DISALLOWED, UNDO_NOTHING,
};
use hermes_gateway::slash_commands_session::{
    ResumeStore, SessionIsolation, SessionRow, SessionSource, SlashPolicy, TopicAction,
    TopicCapabilities,
};

struct Store {
    origins: Vec<(String, SessionSource)>,
    rows: Vec<SessionRow>,
}

impl ResumeStore for Store {
    fn origin_for_session_id(&self, session_id: &str) -> Option<SessionSource> {
        self.origins
            .iter()
            .find(|(id, _)| id == session_id)
            .map(|(_, source)| source.clone())
    }

    fn session_row(&self, session_id: &str) -> Option<SessionRow> {
        self.rows.iter().find(|row| row.id == session_id).cloned()
    }
}

fn source(platform: &str, chat: &str, chat_type: &str, thread: &str, user: &str) -> SessionSource {
    SessionSource {
        platform: platform.to_owned(),
        chat_id: chat.to_owned(),
        chat_type: chat_type.to_owned(),
        thread_id: thread.to_owned(),
        user_id: user.to_owned(),
        ..Default::default()
    }
}

fn row(id: &str, user: &str, chat: &str) -> SessionRow {
    SessionRow {
        id: id.to_owned(),
        source: TELEGRAM.to_owned(),
        user_id: user.to_owned(),
        chat_id: chat.to_owned(),
        chat_type: "dm".to_owned(),
        ..Default::default()
    }
}

#[test]
fn discard_command_is_platform_specific() {
    assert_eq!(discard_command_for("slack"), "/hermes discard");
    assert_eq!(discard_command_for(TELEGRAM), "/discard");
    assert!(paused_left_notice(2, "sid-1", "slack").contains("then /hermes discard."));
    assert!(paused_left_notice(2, "sid-1", TELEGRAM).contains("then /discard."));
}

#[test]
fn paused_followers_counts_only_chat_messages_behind_an_unknown_turn() {
    let rows = vec![
        AdmissionRow {
            admission_id: "lost".into(),
            status: "unknown".into(),
            principal_id: "messaging:42".into(),
            generation: 1,
        },
        AdmissionRow {
            admission_id: "chat-1".into(),
            status: "queued".into(),
            principal_id: "messaging:42".into(),
            generation: 2,
        },
        AdmissionRow {
            admission_id: "chat-2".into(),
            status: "queued".into(),
            principal_id: "messaging:99".into(),
            generation: 2,
        },
        AdmissionRow {
            admission_id: "cron".into(),
            status: "queued".into(),
            principal_id: "automation:tick".into(),
            generation: 2,
        },
    ];
    assert_eq!(count_paused_followers(&rows), 2);
    assert_eq!(lost_turn_ids(&rows), vec!["lost"]);
    let settled = vec![AdmissionRow {
        status: "terminal".into(),
        ..Default::default()
    }];
    assert_eq!(count_paused_followers(&settled), 0);
    assert_eq!(lost_turn_ids(&settled), Vec::<String>::new());
    assert!(discard_done(3).contains("Discarded 3 lost turn(s)"));
    assert!(DISCARD_NOTHING.contains("no turn lost"));
    assert!(HISTORY_UNREADABLE.contains("hermes doctor"));
}

#[test]
fn telegram_private_owner_requires_both_ids_and_a_dm() {
    assert_eq!(
        telegram_private_chat_owner(TELEGRAM, "dm", "67890", "12345"),
        Some(("67890".to_owned(), "12345".to_owned()))
    );
    assert_eq!(
        telegram_private_chat_owner(TELEGRAM, "DM", "67890", ""),
        None
    );
    assert_eq!(
        telegram_private_chat_owner("signal", "dm", "67890", "12345"),
        None
    );
    assert_eq!(
        telegram_private_chat_owner(TELEGRAM, "group", "67890", "12345"),
        None
    );
}

#[test]
fn resume_may_cross_topics_of_one_private_chat_but_not_other_chats() {
    let caller = source(TELEGRAM, "67890", "dm", "topic-b", "12345");
    let sibling = source(TELEGRAM, "67890", "dm", "topic-a", "12345");
    let other_chat = source(TELEGRAM, "99999", "dm", "topic-a", "99999");
    let forum = source(TELEGRAM, "-1001", "group", "topic-a", "12345");
    assert!(private_topic_lanes_of_one_chat(&caller, &sibling));
    assert!(!private_topic_lanes_of_one_chat(&caller, &other_chat));
    assert!(!private_topic_lanes_of_one_chat(&caller, &forum));
    let isolation = SessionIsolation::default();
    assert!(same_origin_chat(&caller, &sibling, isolation));
    assert!(!same_origin_chat(&caller, &other_chat, isolation));
    assert!(!same_origin_chat(&caller, &forum, isolation));
}

#[test]
fn dm_origin_falls_back_to_the_participant_and_fails_closed() {
    let current = source("signal", "", "dm", "", "");
    let origin = source("signal", "", "dm", "", "u1");
    // No chat_id and no participant: the fallback fails closed.
    assert!(!same_dm_origin(&current, &origin));
    let alt_origin = SessionSource {
        user_id_alt: "u-alt".to_owned(),
        ..origin.clone()
    };
    let current_alt = SessionSource {
        user_id_alt: "u-alt".to_owned(),
        ..current.clone()
    };
    assert!(same_dm_origin(&current_alt, &alt_origin));
    assert!(!same_dm_origin(&current_alt, &origin));
    let with_chat = source(TELEGRAM, "c1", "dm", "", "u1");
    assert!(same_dm_origin(&with_chat, &alt_origin));
}

#[test]
fn shared_key_detection_follows_the_isolation_flags() {
    let isolation = SessionIsolation::default();
    let group = source(TELEGRAM, "c1", "group", "", "u1");
    let thread = source(TELEGRAM, "c1", "group", "t1", "u1");
    assert!(!is_shared_session_source(&group, isolation));
    assert!(is_shared_session_source(&thread, isolation));
    let per_user = SessionIsolation {
        group_sessions_per_user: true,
        thread_sessions_per_user: true,
    };
    assert!(!is_shared_session_source(&thread, per_user));
    let mut observe = group.clone();
    observe.shared_session = true;
    assert!(is_shared_session_source(&observe, isolation));
    assert!(!is_shared_session_source(
        &source(TELEGRAM, "c1", "dm", "", "u1"),
        isolation
    ));
    assert!(same_non_dm_origin(&observe, &group, isolation));
}

#[test]
fn stored_rows_are_shared_only_when_the_row_proves_it() {
    let isolation = SessionIsolation::default();
    let mut observe = source(TELEGRAM, "c1", "group", "", "u1");
    observe.shared_session = true;
    let mut plain = row("s1", "u1", "c1");
    plain.chat_type = "group".to_owned();
    assert!(!row_is_shared_session(&observe, &plain, isolation));
    plain.origin_json = "{\"shared_session\": true}".to_owned();
    assert!(row_is_shared_session(&observe, &plain, isolation));
    plain.origin_json = "{}".to_owned();
    plain.user_id.clear();
    assert!(row_is_shared_session(&observe, &plain, isolation));
}

#[test]
fn persisted_rows_prove_owner_and_fail_closed_on_legacy_or_alt_keys() {
    let isolation = SessionIsolation::default();
    let caller = source(TELEGRAM, "c1", "dm", "", "u1");
    let mut own = row("s1", "u1", "c1");
    assert!(persisted_row_proves_owner(&caller, &own, isolation));
    own.user_id = "u2".to_owned();
    assert!(!persisted_row_proves_owner(&caller, &own, isolation));
    own.source.clear();
    assert!(!persisted_row_proves_owner(&caller, &own, isolation));

    // A chat_id-less DM is keyed purely on the participant; an alt-keyed
    // caller is not proven by the legacy user_id column.
    let mut alt_caller = source("signal", "", "dm", "", "u1");
    alt_caller.user_id_alt = "u-alt".to_owned();
    let mut alt_row = row("s1", "u1", "");
    alt_row.source = "signal".to_owned();
    assert!(!persisted_row_proves_owner(
        &alt_caller,
        &alt_row,
        isolation
    ));

    let mut group = source(TELEGRAM, "c1", "group", "", "u1");
    group.shared_session = true;
    let mut shared_row = row("s1", "", "c1");
    shared_row.chat_type = "group".to_owned();
    assert!(persisted_row_proves_owner(&group, &shared_row, isolation));
}

#[test]
fn resume_target_uses_live_origin_then_the_persisted_row() {
    let isolation = SessionIsolation::default();
    let policy = SlashPolicy {
        enabled: true,
        admin_user_ids: vec!["boss".to_owned()],
    };
    let caller = source(TELEGRAM, "c1", "dm", "", "u1");
    let store = Store {
        origins: vec![("live".to_owned(), source(TELEGRAM, "c1", "dm", "", "u1"))],
        rows: vec![row("stored", "u1", "c1")],
    };
    assert!(resume_target_allowed(
        &caller, "live", false, &policy, &store, isolation
    ));
    assert!(resume_target_allowed(
        &caller, "stored", false, &policy, &store, isolation
    ));
    assert!(!resume_target_allowed(
        &caller, "missing", false, &policy, &store, isolation
    ));

    let intruder = source(TELEGRAM, "c1", "dm", "", "u2");
    assert!(!resume_target_allowed(
        &intruder, "stored", false, &policy, &store, isolation
    ));
    assert!(!resume_target_allowed(
        &intruder, "stored", true, &policy, &store, isolation
    ));
    let admin = source(TELEGRAM, "other-chat", "dm", "", "boss");
    assert!(resume_caller_is_admin(&admin, &policy));
    assert!(resume_target_allowed(
        &admin, "stored", true, &policy, &store, isolation
    ));
    // Gating disabled is not an admin grant for cross-origin resume.
    let gating_off = SlashPolicy::default();
    assert!(gating_off.is_admin("u2"));
    assert!(!resume_caller_is_admin(&intruder, &gating_off));
    assert!(!resume_target_allowed(
        &intruder,
        "stored",
        true,
        &gating_off,
        &store,
        isolation
    ));
}

#[test]
fn matrix_listing_rows_are_room_scoped() {
    let isolation = SessionIsolation::default();
    let policy = SlashPolicy::default();
    let caller = source(MATRIX, "room-1", "group", "", "u1");
    let same = row("s1", "u1", "room-1");
    let other = row("s2", "u1", "room-2");
    let store = Store {
        origins: vec![
            ("s1".to_owned(), source(MATRIX, "room-1", "group", "", "u1")),
            ("s2".to_owned(), source(MATRIX, "room-2", "group", "", "u1")),
        ],
        rows: vec![],
    };
    assert!(same_matrix_room(
        &caller,
        store.origin_for_session_id("s1").as_ref()
    ));
    assert!(!same_matrix_room(
        &caller,
        store.origin_for_session_id("s2").as_ref()
    ));
    assert!(resume_row_visible(
        &caller, &same, false, &policy, &store, isolation
    ));
    assert!(!resume_row_visible(
        &caller, &other, false, &policy, &store, isolation
    ));
}

#[test]
fn resume_args_parse_flags_quotes_and_search() {
    let args = parse_resume_args("all full \"Project A Plan\"").unwrap();
    assert!(args.allow_all && args.include_unnamed);
    assert_eq!(args.target, "Project A Plan");
    assert_eq!(args.search_query, None);

    let args = parse_resume_args("--all --cross-room <Session Id>").unwrap();
    assert!(args.allow_all && args.cross_room);
    assert_eq!(args.target, "Session Id");

    let args = parse_resume_args("search release notes").unwrap();
    assert_eq!(args.target, "");
    assert_eq!(args.search_query.as_deref(), Some("release notes"));
    assert_eq!(
        parse_resume_args("search").unwrap().search_query.as_deref(),
        Some("")
    );
    assert_eq!(
        parse_resume_args("find old work")
            .unwrap()
            .search_query
            .as_deref(),
        Some("old work")
    );
    assert!(parse_resume_args("\"unterminated").is_err());
}

#[test]
fn compress_flags_are_parsed_anywhere_and_keep_counts_are_clamped() {
    let request = parse_compress_args("--preview focus topic --aggressive");
    assert!(request.preview && request.aggressive && !request.partial);
    assert_eq!(request.focus_topic.as_deref(), Some("focus topic"));

    let request = parse_compress_args("--dry-run here 3");
    assert!(request.preview && request.partial);
    assert_eq!(request.keep_last, 3);
    assert_eq!(request.focus_topic, None);

    let request = parse_compress_args("up to here 9999");
    assert!(request.partial);
    assert_eq!(request.keep_last, 100);
    assert_eq!(parse_compress_args("--keep=0").keep_last, 1);
    assert_eq!(parse_compress_args("here nope").keep_last, 2);
    assert_eq!(parse_compress_args("").keep_last, 2);
    assert_eq!(MIN_COMPRESS_MESSAGES, 4);
}

#[test]
fn preview_reports_the_boundary_without_writing_and_prefixes_every_line() {
    let history = vec![
        ChatMessage {
            role: "user".into(),
            content: "a".into(),
        },
        ChatMessage {
            role: "assistant".into(),
            content: "b".into(),
        },
        ChatMessage {
            role: "user".into(),
            content: "c".into(),
        },
        ChatMessage {
            role: "assistant".into(),
            content: "d".into(),
        },
        ChatMessage {
            role: "tool".into(),
            content: "ignored".into(),
        },
    ];
    assert_eq!(partial_split_counts(&history, 1), (2, 3));
    let request = parse_compress_args("--preview here 1");
    let reply = compress_preview_reply(&history, &request, "", 1234);
    assert!(reply.starts_with("🗜️ Preview — no changes made."));
    assert!(
        reply.contains("Would compress 2 of 4 message(s) (~1,234 tokens currently in context).")
    );
    assert!(reply.contains("🗜️ Boundary: keeping the last 1 exchange(s) (2 message(s)) verbatim."));
    assert!(reply.contains("Run the command again without --preview to apply."));
    assert!(!reply.contains("ignored"));

    let all_users = vec![ChatMessage {
        role: "assistant".into(),
        content: "x".into(),
    }];
    assert_eq!(partial_split_counts(&all_users, 1), (1, 0));
    let fallback =
        compress_preview_reply(&all_users, &parse_compress_args("--preview here 1"), "", 7);
    assert!(fallback.contains("falling back to full compression"));
    assert!(!fallback.contains("verbatim"));
    let note = compress_preview_reply(&history, &request, "agg note", 7);
    assert!(note.ends_with("agg note"));
}

#[test]
fn compression_reply_surfaces_abort_and_aux_failure_but_never_the_secret() {
    let summary = CompressSummary {
        headline: "Context compressed".into(),
        token_line: "~100 → ~50 tokens".into(),
        note: "additional note".into(),
        noop: false,
        aborted: false,
        refused_would_grow: false,
    };
    let mut compressor = CompressorState::default();
    let lines = manual_compression_reply_lines(&summary, &compressor, "my focus");
    assert_eq!(lines[0], "🗜️ Context compressed");
    assert_eq!(lines[1], "Focus: \"my focus\"");
    assert_eq!(lines[2], "~100 → ~50 tokens");
    assert_eq!(lines[3], "additional note");
    assert!(summary.committed());

    let mut aborted = summary.clone();
    aborted.aborted = true;
    assert!(!aborted.committed());
    compressor.last_compress_aborted = true;
    compressor.last_summary_error = Some("provider said sk-secret123 then stopped".into());
    let lines = manual_compression_reply_lines(&summary, &compressor, "");
    assert_eq!(lines.len(), 4);
    assert!(lines[3].contains("Compression aborted"));
    assert!(lines[3].contains("[REDACTED]"));
    assert!(!lines[3].contains("sk-secret123"));

    compressor.last_compress_aborted = false;
    compressor.last_aux_model_failure_model = Some("aux/model".into());
    compressor.last_aux_model_failure_error = None;
    let lines = manual_compression_reply_lines(&summary, &compressor, "");
    assert!(lines[3].contains("Configured compression model `aux/model` failed (unknown error)"));
    assert_eq!(compress_failed("timeout"), "Compression failed: timeout");
}

#[test]
fn branch_args_and_destinations_follow_each_platforms_key_shape() {
    assert_eq!(parse_branch_args("--here work"), (true, "work".to_owned()));
    assert_eq!(
        parse_branch_args("--HERE  work "),
        (true, "work".to_owned())
    );
    assert_eq!(
        parse_branch_args("work --here"),
        (false, "work --here".to_owned())
    );
    assert_eq!(parse_branch_args(""), (false, String::new()));

    let mut discord = source(DISCORD, "42", "thread", "42", "u1");
    discord.parent_chat_id = "channel-1".to_owned();
    assert_eq!(branch_thread_parent(&discord).as_deref(), Some("channel-1"));
    let dest = branch_dest_source(&discord, "channel-1", "99", "clone");
    assert_eq!(dest.chat_id, "99");
    assert_eq!(dest.chat_type, "thread");
    assert_eq!(dest.thread_id, "99");
    assert_eq!(dest.parent_chat_id, "channel-1");
    assert_eq!(dest.chat_name, "clone");
    assert_eq!(format_thread_ref(DISCORD, "99"), "<#99>");

    let telegram = source(TELEGRAM, "c1", "dm", "t1", "u1");
    assert_eq!(branch_thread_parent(&telegram).as_deref(), Some("c1"));
    let dest = branch_dest_source(&telegram, "c1", "t2", "clone");
    assert_eq!(dest.chat_id, "c1");
    assert_eq!(dest.chat_type, "dm");
    assert_eq!(format_thread_ref(TELEGRAM, "t2"), "`t2`");
    assert_eq!(
        branch_session_id("20260101_000000", "abc123"),
        "20260101_000000_abc123"
    );

    let one = branch_reply(&BranchReply {
        title: "clone".into(),
        msg_count: 1,
        parent: "parent".into(),
        new: "new".into(),
        in_place: true,
        thread_fallback: false,
        thread_ref: String::new(),
    });
    assert!(one.contains("(1 message copied)"));
    assert!(one.contains("Use `/resume`"));
    let threaded = branch_reply(&BranchReply {
        title: "clone".into(),
        msg_count: 2,
        parent: "parent".into(),
        new: "new".into(),
        in_place: false,
        thread_fallback: false,
        thread_ref: "<#99>".into(),
    });
    assert!(threaded.contains("(2 messages copied)"));
    assert!(threaded.contains("Thread: <#99>"));
    assert!(threaded.contains("this chat stays on it"));
}

#[test]
fn undo_count_and_preview_follow_the_handler() {
    assert_eq!(undo_count(""), Ok(1));
    assert_eq!(undo_count("3 extra"), Ok(3));
    assert_eq!(undo_count("0"), Ok(1));
    assert_eq!(undo_count("-5"), Ok(1));
    assert_eq!(undo_count("many"), Err("many".to_owned()));
    assert_eq!(
        undo_invalid_count("many"),
        "Invalid count \"many\" — use /undo or /undo N."
    );
    assert_eq!(UNDO_NOTHING, "Nothing to undo.");
    assert_eq!(undo_preview("short"), "short");
    let long = "a".repeat(205);
    assert_eq!(undo_preview(&long).chars().count(), 203);
    assert!(undo_preview(&long).ends_with("..."));
    assert!(undo_removed(2, 3, "backup").contains("Undid 2 turn(s) (3 message(s))"));
}

#[test]
fn save_parsing_normalizes_formats_and_strips_chat_input_paths() {
    assert!(parse_save_args("").is_err());
    assert_eq!(parse_save_args("").unwrap_err(), SAVE_USAGE);
    assert_eq!(
        parse_save_args("md notes.md redact").unwrap(),
        ("md".to_owned(), true)
    );
    assert_eq!(
        parse_save_args("markdown --redact").unwrap(),
        ("md".to_owned(), true)
    );
    assert_eq!(
        parse_save_args("snapshot").unwrap(),
        ("json".to_owned(), false)
    );
    assert!(parse_save_args("exe")
        .unwrap_err()
        .starts_with("Unknown format 'exe'"));
    assert_eq!(normalize_save_format(" HTML ").unwrap(), "html");
    assert_eq!(
        save_filename("../../secret.html", "s1", "html"),
        "secret.html"
    );
    assert_eq!(
        save_filename("..\\..\\secrets.md", "s1", "md"),
        "secrets.md"
    );
    assert_eq!(save_filename("", "s!1", "json"), "hermes_session_s1.json");
}

#[test]
fn listing_format_numbers_only_non_current_rows() {
    let rows = vec![
        SessionRow {
            id: "s1".into(),
            title: "Current".into(),
            preview: "x".repeat(50),
            is_current_session: true,
            ..Default::default()
        },
        SessionRow {
            id: "s2".into(),
            title: "Older".into(),
            source: TELEGRAM.into(),
            preview: "tail".into(),
            ..Default::default()
        },
    ];
    let listing = format_gateway_session_listing(
        &rows,
        true,
        &resume_listing_title(false, None),
        None,
        Some("/resume all"),
    );
    assert!(listing.starts_with("📋 **Named Sessions**"));
    assert!(listing.contains("• **Current** (current) — `s1` — _"));
    assert!(listing.contains("1. **Older** `telegram` — `s2` — _tail_"));
    assert!(listing.contains("Resume: `/resume all 1`"));
    assert!(listing.contains("More: `/resume all`"));
    assert_eq!(resume_listing_title(true, None), "Sessions");
    assert_eq!(
        resume_listing_title(false, Some("abc")),
        "Sessions matching “abc”"
    );

    let empty = format_gateway_session_listing(&[], false, "Named Sessions", Some("notice"), None);
    assert!(empty.contains("No sessions found."));
    assert!(empty.ends_with("notice"));
}

#[test]
fn resume_picks_and_replies_match_the_count() {
    let rows = vec![
        SessionRow {
            id: "current".into(),
            is_current_session: true,
            ..Default::default()
        },
        SessionRow {
            id: "old".into(),
            title: "Old".into(),
            ..Default::default()
        },
    ];
    assert_eq!(resume_pick(&rows, 0).map(|row| row.id.as_str()), None);
    assert_eq!(
        resume_pick(&rows, 1).map(|row| row.id.as_str()),
        Some("old")
    );
    assert_eq!(resume_pick(&rows, 2), None);
    assert_eq!(
        resume_reply("Old", 0),
        "↻ Resumed session **Old**. Conversation restored."
    );
    assert_eq!(
        resume_reply("Old", 1),
        "↻ Resumed session **Old** (1 message). Conversation restored."
    );
    assert_eq!(
        resume_reply("Old", 2),
        "↻ Resumed session **Old** (2 messages). Conversation restored."
    );
}

#[test]
fn reset_and_title_replies_preserve_upstream_text() {
    let reply = reset_reply(
        "✨ Session reset! Starting fresh.",
        "",
        "\n✦ Tip: try /topic",
        2,
        "sid-1",
        "slack",
    );
    assert!(reply.contains("✨ Session reset! Starting fresh."));
    assert!(reply.contains("2 message(s) you sent while the previous conversation was paused"));
    assert!(reply.contains("/resume sid-1, then /hermes discard."));
    assert!(reply.ends_with("\n✦ Tip: try /topic"));

    let titled = reset_title_plan("header", Ok(Some("My Title".to_owned())));
    assert_eq!(titled.header, "✨ New session started: My Title");
    assert_eq!(titled.set_title.as_deref(), Some("My Title"));
    assert!(reset_title_plan("header", Err("bad".to_owned()))
        .note
        .contains("Title rejected: bad"));
    assert_eq!(
        reset_title_plan("header", Ok(None)).note,
        "\n⚠️ Title is empty after cleanup — session started untitled."
    );

    assert_eq!(
        title_current_reply("s1", None),
        "📌 Session: `s1`\nNo title set. Usage: `/title My Session Name`"
    );
    assert_eq!(
        title_current_reply("s1", Some("T")),
        "📌 Session: `s1`\nTitle: **T**"
    );
    assert_eq!(title_set_reply("T"), "✏️ Session title set: **T**");
    assert_eq!(title_error_reply("bad"), "⚠️ bad");
    assert!(TITLE_EMPTY_AFTER_CLEAN.contains("printable"));
}

#[test]
fn topic_dispatch_and_capability_refusals_keep_their_order() {
    assert_eq!(topic_action(" help "), TopicAction::Help);
    assert_eq!(topic_action("OFF"), TopicAction::Disable);
    assert_eq!(topic_action("s1"), TopicAction::Restore("s1".into()));
    assert_eq!(topic_action(""), TopicAction::Enable);
    let caps = TopicCapabilities {
        checked: true,
        has_topics_enabled: Some(false),
        allows_users_to_create_topics: Some(false),
    };
    assert_eq!(topic_capability_block(&caps), Some(TOPIC_TOPICS_DISABLED));
    let caps = TopicCapabilities {
        checked: true,
        has_topics_enabled: Some(true),
        allows_users_to_create_topics: Some(false),
    };
    assert_eq!(topic_capability_block(&caps), Some(TOPIC_USER_DISALLOWED));
    let caps = TopicCapabilities::default();
    assert_eq!(topic_capability_block(&caps), None);
    assert!(topic_bound_status("", "s1").contains("Untitled session"));
    assert!(!TOPIC_RESTORE_NEEDS_TOPIC.contains("thread_id"));
}

#[test]
fn retry_undo_and_compress_refusals_are_decided_before_writes() {
    assert_eq!(RETRY_NO_PREVIOUS, "No previous message to retry.");
    assert_eq!(
        retry_unsafe("bad content"),
        "Cannot retry that message safely: bad content"
    );
    let history = vec![
        ChatMessage {
            role: "user".into(),
            content: "a".into(),
        },
        ChatMessage {
            role: "tool".into(),
            content: "b".into(),
        },
        ChatMessage {
            role: "assistant".into(),
            content: "c".into(),
        },
        ChatMessage {
            role: "user".into(),
            content: "d".into(),
        },
    ];
    assert_eq!(user_message_count(&history), 2);
}
