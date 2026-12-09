//! Parity tests for `gateway/kanban_watchers_notifier.py` @ a6d60ed.
//!
//! Derived from `tests/gateway/test_kanban_notifier.py`,
//! `test_kanban_notifier_wake_only_ordering.py`,
//! `test_kanban_notifier_apiserver_wake.py`,
//! `test_kanban_notifier_dm_thread_route.py`,
//! `test_kanban_notifier_telegram_topic_route.py`,
//! `test_kanban_notifier_zero_sub_gate.py` and
//! `test_kanban_changes_requested_notifier.py`. The gateway boundary seams are
//! recorded by a test double; no production path uses it.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use hermes_gateway::kanban_watchers_notifier::{
    active_platforms, adapter_for_subscription, board_needs_writable_open, build_wake_plan,
    claim_gate, chat_type_of, deliver, diagnostic_event, format_event, is_terminal_kind,
    notifier_profiles, resolve_board_paths, safe_review_reason, subscription_key, wake_scope_id,
    AdapterChoices, AdapterHandle, BoardMeta, Claim, ClaimGate, CollectorConfig, DeliverOutcome,
    Event, FormatState, NotifierOps, NotificationView, ProfileRoute, RouteContext, SendOutcome,
    Subscription, Task, WakeError, WakeRequest, WarnOnce, MAX_SEND_FAILURES, TERMINAL_KINDS,
    WAKE_KINDS,
};

#[derive(Default)]
struct EventLog {
    pings: Vec<(String, Value)>,
    ping_ids: Vec<i64>,
    artifacts: usize,
    wakes: Vec<WakeRequest>,
    rewinds: usize,
    advances: usize,
    unsubscribes: usize,
}

#[derive(Clone, Copy)]
enum WakeBehavior {
    Accept,
    NotAccepted,
    Fail,
}

struct RecordingOps {
    adapter: AdapterHandle,
    push: bool,
    known: HashSet<String>,
    warnings_enabled: bool,
    multiplex: bool,
    profiles: HashSet<String>,
    fail_send: bool,
    wake_behavior: WakeBehavior,
    scope: Option<String>,
    scope_fails: bool,
    log: Mutex<EventLog>,
}

impl RecordingOps {
    fn new(push: bool) -> Self {
        let mut known = HashSet::new();
        known.insert("telegram".to_string());
        known.insert("api_server".to_string());
        known.insert("slack".to_string());
        known.insert("discord".to_string());
        Self {
            adapter: Arc::new(1u8),
            push,
            known,
            warnings_enabled: true,
            multiplex: false,
            profiles: HashSet::new(),
            fail_send: false,
            wake_behavior: WakeBehavior::Accept,
            scope: None,
            scope_fails: false,
            log: Mutex::new(EventLog::default()),
        }
    }
}

impl NotifierOps for RecordingOps {
    fn is_known_platform(&self, platform: &str) -> bool {
        self.known.contains(platform)
    }

    fn adapter_for(
        &self,
        _platform: &str,
        _sub: &Subscription,
        _owner_profile: Option<&str>,
    ) -> Option<AdapterHandle> {
        Some(self.adapter.clone())
    }

    fn supports_push(&self, _adapter: &AdapterHandle) -> bool {
        self.push
    }

    fn scope_id_for_chat(&self, _chat_id: &str) -> Result<Option<String>, String> {
        if self.scope_fails {
            Err("lookup unavailable".to_string())
        } else {
            Ok(self.scope.clone())
        }
    }

    fn profile_exists(&self, profile: &str) -> bool {
        self.profiles.contains(profile)
    }

    fn warning_notifications_enabled(&self, _platform: &str) -> bool {
        self.warnings_enabled
    }

    fn multiplex_profiles(&self) -> bool {
        self.multiplex
    }

    fn send_ping(
        &self,
        _adapter: &AdapterHandle,
        _sub: &Subscription,
        text: &str,
        metadata: &Value,
    ) -> Result<SendOutcome, String> {
        if self.fail_send {
            return Err("send failed".to_string());
        }
        self.log
            .lock()
            .unwrap()
            .pings
            .push((text.to_string(), metadata.clone()));
        Ok(SendOutcome::Delivered)
    }

    fn record_ping(&self, _board: Option<&str>, _sub: &Subscription, event_id: i64) {
        self.log.lock().unwrap().ping_ids.push(event_id);
    }

    fn deliver_artifacts(
        &self,
        _adapter: &AdapterHandle,
        _sub: &Subscription,
        _event: &Event,
        _task: Option<&Task>,
    ) -> Result<(), String> {
        self.log.lock().unwrap().artifacts += 1;
        Ok(())
    }

    fn deliver_wake(&self, request: &WakeRequest) -> Result<(), WakeError> {
        self.log.lock().unwrap().wakes.push(request.clone());
        match self.wake_behavior {
            WakeBehavior::Accept => Ok(()),
            WakeBehavior::NotAccepted => Err(WakeError::NotAccepted),
            WakeBehavior::Fail => Err(WakeError::Failed("wake failed".to_string())),
        }
    }

    fn rewind(&self, _claim: &Claim) {
        self.log.lock().unwrap().rewinds += 1;
    }

    fn advance(&self, _claim: &Claim) {
        self.log.lock().unwrap().advances += 1;
    }

    fn unsubscribe(&self, _claim: &Claim) {
        self.log.lock().unwrap().unsubscribes += 1;
    }
}

fn telegram_sub(mode: &str) -> Subscription {
    Subscription {
        task_id: "t_1".to_string(),
        platform: "telegram".to_string(),
        chat_id: "chat-1".to_string(),
        thread_id: None,
        chat_type: Some("dm".to_string()),
        delivery_mode: Some(mode.to_string()),
        ..Subscription::default()
    }
}

fn completed_claim(sub: Subscription) -> Claim {
    Claim {
        sub,
        events: vec![Event::new(
            7,
            "completed",
            Some(json!({"summary": "done once"})),
        )],
        task: Some(Task {
            id: "t_1".to_string(),
            title: "notify once".to_string(),
            assignee: "worker".to_string(),
            session_id: "worker-session".to_string(),
            result: String::new(),
            status: "ready".to_string(),
        }),
        board: Some("default".to_string()),
        cursor: 7,
        old_cursor: 0,
    }
}

fn view(claim: &Claim) -> NotificationView {
    // The production constructor is public; this uses the same frozen shape.
    NotificationView::from_claim(claim)
}

#[test]
fn terminal_kinds_and_diagnostic_event_match_upstream() {
    assert_eq!(TERMINAL_KINDS.len(), 11);
    assert_eq!(WAKE_KINDS.len(), 8);
    assert!(is_terminal_kind("archived"));
    assert!(is_terminal_kind("review_requested"));
    assert!(is_terminal_kind("block_loop_detected"));
    assert!(!is_terminal_kind("ready"));
    assert!(diagnostic_event("crashed", None));
    assert!(diagnostic_event("timed_out", None));
    assert!(!diagnostic_event(
        "blocked",
        Some(&json!({"kind": "needs_input"}))
    ));
    assert!(diagnostic_event(
        "block_loop_detected",
        Some(&json!({"kind": "transient"}))
    ));
    assert!(diagnostic_event("status", Some(&json!({"status": "triage"}))));
    assert!(!diagnostic_event(
        "status",
        Some(&json!({"status": "ready"}))
    ));
}

#[test]
fn safe_review_reason_redacts_secret_path_and_truncates() {
    let secret = format!("sk-{}", "x".repeat(32));
    let reason = format!(
        "See /Users/alice/private/review.log token={} {}",
        secret,
        "y".repeat(300)
    );
    let rendered = safe_review_reason(Some(&reason), 160);
    assert!(!rendered.contains("/Users/alice"));
    assert!(!rendered.contains(&secret));
    assert!(rendered.contains("[local path]"));
    assert!(rendered.ends_with('…'));
    assert_eq!(rendered.chars().count(), 160);
    assert_eq!(safe_review_reason(Some("plain   reason"), 160), "plain reason");
    assert_eq!(safe_review_reason(None, 160), "");
}

#[test]
fn wake_scope_id_prefers_persisted_metadata_and_fails_open() {
    let metadata = json!({"scope_id": "T_PERSISTED", "guild_id": "T_OTHER"});
    assert_eq!(
        wake_scope_id(Some(&metadata), "chat", |_| Ok(Some(
            "T_LIVE".to_string()
        ))),
        Some("T_PERSISTED".to_string())
    );
    assert_eq!(
        wake_scope_id(None, "chat", |chat| {
            assert_eq!(chat, "chat");
            Ok(Some("T_LIVE".to_string()))
        }),
        Some("T_LIVE".to_string())
    );
    assert_eq!(
        wake_scope_id(None, "chat", |_| Err("lookup failed".to_string())),
        None
    );
}

fn route(platform: &str, guild: Option<&str>, chat: Option<&str>, profile: &str) -> ProfileRoute {
    ProfileRoute {
        name: String::new(),
        platform: platform.to_string(),
        profile: profile.to_string(),
        guild_id: guild.map(str::to_string),
        chat_id: chat.map(str::to_string),
        thread_id: None,
        user_id: None,
        enabled: true,
        bot_profile: None,
    }
}

fn dm_thread_sub(platform: &str, chat: &str, chat_type: &str) -> Subscription {
    Subscription {
        task_id: "t_dm".to_string(),
        platform: platform.to_string(),
        chat_id: chat.to_string(),
        thread_id: Some("1234567890.123456".to_string()),
        chat_type: Some(chat_type.to_string()),
        user_id: Some("U_CREATOR".to_string()),
        notifier_profile: Some("default".to_string()),
        delivery_mode: Some("notify+wake".to_string()),
        delivery_metadata: Some(json!({"scope_id": "T_TEST", "chat_type": chat_type})),
        ..Subscription::default()
    }
}

fn route_context<'a>(
    routes: &'a [ProfileRoute],
    served: &'a HashSet<String>,
    profile_adapters: &'a HashMap<String, HashSet<String>>,
) -> RouteContext<'a> {
    RouteContext {
        multiplex: true,
        routes,
        profile_adapters,
        notifier_profile: Some("default"),
        primary_profile: "default",
        served_profiles: served,
        session_owned_by_profile: false,
    }
}

#[test]
fn dm_thread_route_gate_follows_upstream_examples() {
    let primary: AdapterHandle = Arc::new(7u8);
    let profile_adapters = HashMap::new();
    let served = HashSet::from(["default".to_string(), "household".to_string()]);
    let sub = dm_thread_sub("slack", "D_TEST", "dm");
    let choices = || AdapterChoices {
        authorized: Some(primary.clone()),
        primary: Some(primary.clone()),
    };

    let unrelated = [route("slack", Some("T_TEST"), Some("C_OTHER"), "household")];
    let context = route_context(&unrelated, &served, &profile_adapters);
    let mut warns = WarnOnce::default();
    let adapter = adapter_for_subscription(
        choices(),
        "slack",
        &sub,
        Some("default"),
        &context,
        &mut warns,
    );
    assert!(adapter.is_some(), "an unrelated channel route must not refuse a DM thread");
    assert!(warns.is_empty());

    let pinned = [route("slack", Some("T_TEST"), Some("D_TEST"), "household")];
    let context = route_context(&pinned, &served, &profile_adapters);
    assert!(adapter_for_subscription(
        choices(),
        "slack",
        &sub,
        Some("default"),
        &context,
        &mut WarnOnce::default(),
    )
    .is_none());

    // A chat_id that is the thread's own id has no knowable parent: the earlier
    // channel route still refuses it (#110919).
    let discord = dm_thread_sub("discord", "post", "thread");
    let mut discord_routes = vec![route("discord", Some("T_TEST"), Some("C_OTHER"), "household")];
    discord_routes.push(route("discord", Some("T_TEST"), Some("post"), "household"));
    let context = route_context(&discord_routes, &served, &profile_adapters);
    assert!(adapter_for_subscription(
        choices(),
        "discord",
        &discord,
        Some("default"),
        &context,
        &mut WarnOnce::default(),
    )
    .is_none());
}

#[test]
fn forum_topic_route_does_not_swallow_another_teams_group() {
    let primary: AdapterHandle = Arc::new(9u8);
    let profile_adapters = HashMap::new();
    let served = HashSet::from([
        "default".to_string(),
        "teama".to_string(),
        "teamb".to_string(),
    ]);
    let routes = [
        route("telegram", None, Some("-1002222222222"), "teamb"),
        route("telegram", None, Some("-1001111111111"), "teama"),
    ];
    let mut sub = dm_thread_sub("telegram", "-1001111111111", "group");
    sub.thread_id = Some("77".to_string());
    sub.notifier_profile = Some("teama".to_string());
    sub.delivery_metadata = Some(json!({"chat_type": "group", "thread_id": "77"}));
    let context = route_context(&routes, &served, &profile_adapters);
    let adapter = adapter_for_subscription(
        AdapterChoices {
            authorized: Some(primary.clone()),
            primary: Some(primary.clone()),
        },
        "telegram",
        &sub,
        Some("teama"),
        &context,
        &mut WarnOnce::default(),
    );
    assert!(adapter.is_some());
    assert!(Arc::ptr_eq(adapter.as_ref().unwrap(), &primary));

    let wrong_owner = [
        route("telegram", None, Some("-1001111111111"), "teama"),
    ];
    let context = route_context(&wrong_owner, &served, &profile_adapters);
    sub.notifier_profile = Some("teamb".to_string());
    assert!(adapter_for_subscription(
        AdapterChoices {
            authorized: Some(primary.clone()),
            primary: Some(primary.clone()),
        },
        "telegram",
        &sub,
        Some("teamb"),
        &context,
        &mut WarnOnce::default(),
    )
    .is_none());
}

#[test]
fn unroutable_and_anchorless_rows_warn_once() {
    let mut warns = WarnOnce::default();
    let mut sub = dm_thread_sub("slack", "D_TEST", "dm");
    sub.delivery_metadata = Some(json!({"scope_id": "T_TEST"}));
    assert!(warns.anchorless_thread(&sub, "slack"));
    assert!(!warns.anchorless_thread(&sub, "slack"));
    assert_eq!(warns.len(), 1);

    let mut warns = WarnOnce::default();
    assert!(warns.unroutable(&sub, "slack", "pinned elsewhere"));
    assert!(!warns.unroutable(&sub, "slack", "pinned elsewhere"));
    assert_eq!(warns.len(), 1);

    let mut with_parent = dm_thread_sub("slack", "D_TEST", "dm");
    with_parent.delivery_metadata =
        Some(json!({"scope_id": "T_TEST", "parent_chat_id": "C_PARENT"}));
    let mut warns = WarnOnce::default();
    assert!(!warns.anchorless_thread(&with_parent, "slack"));
    assert!(warns.is_empty());
}

#[test]
fn formatters_match_the_bundled_english_catalog() {
    let mut claim = completed_claim(telegram_sub("notify"));
    claim.sub.task_id = "t_format".to_string();
    claim.task.as_mut().unwrap().id = "t_format".to_string();
    let view = view(&claim);
    let mut state = FormatState::default();
    let completed = format_event(&claim.events[0], &view, &mut state, "").unwrap();
    assert_eq!(
        completed,
        "✔ [default] @worker Kanban t_format done — notify once\ndone once"
    );
    assert_eq!(state.handoff.as_deref(), Some("done once"));

    let changes = Event::new(
        2,
        "changes_requested",
        Some(json!({
            "reason": "Tests need updates",
            "reviewer": "claude-qa",
            "implementer": "codex-cua"
        })),
    );
    let mut state = FormatState::default();
    let message = format_event(&changes, &view, &mut state, "").unwrap();
    assert_eq!(
        message,
        "🛑 [default] Kanban t_format review requested changes/BLOCK: Tests need updates — reviewer @claude-qa → implementer @codex-cua"
    );
    assert_eq!(state.review_detail.as_deref(), Some("Tests need updates"));

    let technical = Event::new(
        3,
        "block_loop_detected",
        Some(json!({
            "reason": "waiting on upstream",
            "kind": "transient",
            "recurrences": 2
        })),
    );
    let message = format_event(&technical, &view, &mut FormatState::default(), "").unwrap();
    assert!(message.contains("for orchestration attention"));
    assert!(!message.contains("human decision"));
    assert!(message.contains("TRIAGE"));
    assert!(message.contains("waiting on upstream"));

    let decision = Event::new(
        4,
        "block_loop_detected",
        Some(json!({
            "reason": "Which API key should this use?",
            "kind": "needs_input",
            "recurrences": 2
        })),
    );
    let message = format_event(&decision, &view, &mut FormatState::default(), "").unwrap();
    assert!(message.contains("needs a human decision"));
    assert!(message.contains("Which API key should this use?"));

    let timeout = Event::new(5, "timed_out", Some(json!({"limit_seconds": 90})));
    let message = format_event(&timeout, &view, &mut FormatState::default(), "").unwrap();
    assert!(message.contains("its 2-minute limit"));
    let archived = Event::new(6, "archived", None);
    assert!(format_event(&archived, &view, &mut FormatState::default(), "").is_none());
}

#[test]
fn notify_mode_checkpoints_the_ping_and_advances() {
    let ops = RecordingOps::new(true);
    let claim = completed_claim(telegram_sub("notify"));
    let mut counts = HashMap::new();
    assert_eq!(deliver(&claim, &ops, &mut counts), DeliverOutcome::Complete);
    let log = ops.log.lock().unwrap();
    assert_eq!(log.pings.len(), 1);
    assert_eq!(log.ping_ids, vec![7]);
    assert_eq!(log.artifacts, 1);
    assert!(log.wakes.is_empty());
    assert_eq!(log.advances, 1);
    assert_eq!(log.rewinds, 0);
    drop(log);
    assert!(counts.is_empty());

    // A fresh watcher replays the claim but the durable ping checkpoint keeps
    // the text send from landing twice.
    let mut replay = claim.clone();
    replay.sub.last_ping_event_id = 7;
    let ops = RecordingOps::new(true);
    let mut counts = HashMap::new();
    assert_eq!(deliver(&replay, &ops, &mut counts), DeliverOutcome::Complete);
    assert!(ops.log.lock().unwrap().pings.is_empty());
}

#[test]
fn wake_only_advances_only_after_a_successful_wake() {
    let ops = RecordingOps::new(true);
    let claim = completed_claim(telegram_sub("wake"));
    let mut counts = HashMap::new();
    assert_eq!(deliver(&claim, &ops, &mut counts), DeliverOutcome::Complete);
    let log = ops.log.lock().unwrap();
    assert!(log.pings.is_empty());
    assert_eq!(log.wakes.len(), 1);
    assert_eq!(log.advances, 1);
    assert_eq!(log.rewinds, 0);
    drop(log);

    let mut failing = RecordingOps::new(true);
    failing.wake_behavior = WakeBehavior::Fail;
    let mut counts = HashMap::new();
    assert_eq!(deliver(&claim, &failing, &mut counts), DeliverOutcome::Failed);
    let log = failing.log.lock().unwrap();
    assert_eq!(log.rewinds, 1);
    assert_eq!(log.advances, 0);
    assert_eq!(log.wakes.len(), 1);
    drop(log);
    assert_eq!(counts.len(), 1);
    assert_eq!(counts.values().copied().next(), Some(1));

    let key = subscription_key(&claim.sub, "telegram");
    counts.insert(key.clone(), MAX_SEND_FAILURES - 1);
    let mut capped = RecordingOps::new(true);
    capped.wake_behavior = WakeBehavior::Fail;
    assert_eq!(deliver(&claim, &capped, &mut counts), DeliverOutcome::Failed);
    assert_eq!(capped.log.lock().unwrap().unsubscribes, 1);
    assert!(!counts.contains_key(&key));
}

#[test]
fn notify_wake_failure_keeps_the_ping_checkpoint() {
    let mut claim = completed_claim(telegram_sub("notify+wake"));
    let mut ops = RecordingOps::new(true);
    ops.wake_behavior = WakeBehavior::Fail;
    let mut counts = HashMap::new();
    assert_eq!(deliver(&claim, &ops, &mut counts), DeliverOutcome::Failed);
    assert_eq!(ops.log.lock().unwrap().pings.len(), 1);
    assert_eq!(ops.log.lock().unwrap().rewinds, 1);

    claim.sub.last_ping_event_id = 7;
    assert_eq!(deliver(&claim, &ops, &mut counts), DeliverOutcome::Failed);
    assert_eq!(ops.log.lock().unwrap().pings.len(), 1);
    assert_eq!(ops.log.lock().unwrap().wakes.len(), 2);
    assert_eq!(counts.values().copied().next(), Some(2));
}

#[test]
fn non_push_wake_targets_the_subscription_destination() {
    let mut claim = completed_claim(telegram_sub("notify+wake"));
    claim.sub.platform = "api_server".to_string();
    claim.sub.chat_id = "origin-session".to_string();
    let ops = RecordingOps::new(false);
    let mut counts = HashMap::new();
    assert_eq!(deliver(&claim, &ops, &mut counts), DeliverOutcome::Complete);
    let log = ops.log.lock().unwrap();
    assert!(log.pings.is_empty());
    assert_eq!(log.wakes.len(), 1);
    assert_eq!(log.wakes[0].session_key, "origin-session");
    assert_eq!(log.wakes[0].source.chat_type, "dm");
    assert_eq!(log.wakes[0].category, "result");
    assert!(!log.wakes[0].text.contains("worker-session"));
    assert!(log.wakes[0].text.contains("done once"));
    assert!(log.wakes[0]
        .text
        .to_ascii_lowercase()
        .contains("do not recreate"));
    drop(log);

    let mut failing = RecordingOps::new(false);
    failing.wake_behavior = WakeBehavior::Fail;
    let mut counts = HashMap::new();
    assert_eq!(deliver(&claim, &failing, &mut counts), DeliverOutcome::Failed);
    assert_eq!(failing.log.lock().unwrap().rewinds, 1);
    assert_eq!(failing.log.lock().unwrap().wakes[0].session_key, "origin-session");
}

#[test]
fn wake_not_accepted_rewinds_without_dropping_the_sub() {
    let mut ops = RecordingOps::new(true);
    ops.wake_behavior = WakeBehavior::NotAccepted;
    let claim = completed_claim(telegram_sub("notify+wake"));
    let mut counts = HashMap::new();
    assert_eq!(deliver(&claim, &ops, &mut counts), DeliverOutcome::AdapterRewound);
    let log = ops.log.lock().unwrap();
    assert_eq!(log.rewinds, 1);
    assert_eq!(log.unsubscribes, 0);
    assert_eq!(log.advances, 0);
    assert!(counts.is_empty());
}

#[test]
fn warning_notifications_split_diagnostic_and_result_wakes() {
    let mut claim = completed_claim(telegram_sub("wake"));
    claim.events.push(Event::new(8, "crashed", None));
    let mut ops = RecordingOps::new(true);
    ops.warnings_enabled = false;
    let mut counts = HashMap::new();
    assert_eq!(deliver(&claim, &ops, &mut counts), DeliverOutcome::Complete);
    let log = ops.log.lock().unwrap();
    assert_eq!(log.wakes.len(), 2);
    let categories: Vec<_> = log.wakes.iter().map(|wake| wake.category).collect();
    assert!(categories.contains(&"diagnostic"));
    assert!(categories.contains(&"result"));
    assert_eq!(log.advances, 1);
}

#[test]
fn archive_is_silent_but_consumes_the_event_and_unsubscribes() {
    let mut claim = completed_claim(telegram_sub("notify+wake"));
    claim.events = vec![Event::new(9, "archived", None)];
    claim.task.as_mut().unwrap().status = "archived".to_string();
    let ops = RecordingOps::new(true);
    let mut counts = HashMap::new();
    assert_eq!(deliver(&claim, &ops, &mut counts), DeliverOutcome::Complete);
    let log = ops.log.lock().unwrap();
    assert!(log.pings.is_empty());
    assert!(log.wakes.is_empty());
    assert_eq!(log.advances, 1);
    assert_eq!(log.unsubscribes, 1);
}

#[test]
fn wake_plan_carries_the_worker_handoff_and_persisted_scope() {
    let mut claim = completed_claim(telegram_sub("notify+wake"));
    claim.sub.delivery_metadata = Some(json!({"scope_id": "T_PERSISTED"}));
    let view = view(&claim);
    let mut state = FormatState::default();
    let _ = format_event(&claim.events[0], &view, &mut state, "");
    let plan = build_wake_plan(
        &claim,
        &claim.events,
        &view,
        &state,
        true,
        Some("T_PERSISTED"),
    );
    assert_eq!(plan.session_key, "worker-session");
    assert_eq!(plan.source.scope_id, "T_PERSISTED");
    assert!(plan.text.contains("Result: done once"));
    assert!(plan.text.contains("[kanban] Task t_1 completed."));
    assert!(plan.text.contains("do not recreate"));
    assert_eq!(plan.display_text, "[kanban] Task t_1 completed.");

    let mut notify_only = claim.clone();
    notify_only.sub.delivery_mode = Some("notify".to_string());
    let plan = build_wake_plan(
        &notify_only,
        &notify_only.events,
        &view,
        &state,
        true,
        None,
    );
    assert!(plan.kinds.is_empty());
    assert!(plan.text.is_empty());
}

#[test]
fn collection_gates_skip_zero_sub_boards_and_inactive_platforms() {
    assert!(!board_needs_writable_open(Ok(0)));
    assert!(board_needs_writable_open(Ok(1)));
    assert!(board_needs_writable_open(Err(())));

    let boards = [
        BoardMeta {
            slug: "alpha".to_string(),
            db_path: Some("/tmp/pinned.db".to_string()),
        },
        BoardMeta {
            slug: "beta".to_string(),
            db_path: Some("/tmp/pinned.db".to_string()),
        },
        BoardMeta {
            slug: "gamma".to_string(),
            db_path: None,
        },
    ];
    let paths = resolve_board_paths(&boards, |slug| Some(format!("/tmp/{slug}.db")));
    assert_eq!(paths.len(), 2);
    assert_eq!(paths[0].0, "alpha");
    assert_eq!(paths[1].0, "gamma");

    let sub = telegram_sub("notify");
    let mut other_chat = sub.clone();
    other_chat.chat_id = "chat-2".to_string();
    assert_ne!(
        subscription_key(&sub, "telegram"),
        subscription_key(&other_chat, "telegram")
    );
    assert!(matches!(
        claim_gate(&sub, &HashSet::new(), true),
        ClaimGate::InactivePlatform
    ));
    let active = HashSet::from(["telegram".to_string()]);
    assert!(matches!(claim_gate(&sub, &active, false), ClaimGate::NoAdapter));
    assert!(matches!(claim_gate(&sub, &active, true), ClaimGate::Claim));

    let mut secondary = HashMap::new();
    secondary.insert("writer".to_string(), HashSet::from(["discord".to_string()]));
    let platforms = active_platforms(&active, &secondary);
    assert!(platforms.contains("telegram"));
    assert!(platforms.contains("discord"));

    let routes = [route("discord", None, Some("C_1"), "writer")];
    let config = CollectorConfig {
        notifier_profile: Some("writer".to_string()),
        include_unowned: false,
        gc_due: false,
        gc_retention_days: 30,
    };
    let profiles = notifier_profiles(&config, &secondary, true, &routes, &platforms);
    assert!(profiles.contains("writer"));
    let profiles = notifier_profiles(&config, &secondary, false, &routes, &platforms);
    assert!(!profiles.contains("writer"));
}

#[test]
fn wake_source_uses_persisted_chat_type_not_a_hardcoded_group() {
    let claim = completed_claim(telegram_sub("notify+wake"));
    let view = view(&claim);
    let mut state = FormatState::default();
    let _ = format_event(&claim.events[0], &view, &mut state, "");
    let plan = build_wake_plan(&claim, &claim.events, &view, &state, true, None);
    assert_eq!(plan.source.chat_type, "dm");
    assert_eq!(plan.source.chat_id, "chat-1");

    let mut legacy = claim.clone();
    legacy.sub.chat_type = None;
    let plan = build_wake_plan(&legacy, &legacy.events, &view, &state, true, None);
    assert_eq!(plan.source.chat_type, "group");
    assert_eq!(chat_type_of(&legacy.sub, None), "");
}

#[test]
fn unknown_platform_advances_without_delivery() {
    let ops = RecordingOps::new(true);
    let mut claim = completed_claim(telegram_sub("notify"));
    claim.sub.platform = "unlisted".to_string();
    claim.sub.delivery_mode = Some("wake".to_string());
    let mut counts = HashMap::new();
    assert_eq!(deliver(&claim, &ops, &mut counts), DeliverOutcome::UnknownPlatform);
    let log = ops.log.lock().unwrap();
    assert_eq!(log.advances, 1);
    assert!(log.pings.is_empty());
    assert!(log.wakes.is_empty());
}

#[test]
fn send_failure_rewinds_and_keeps_the_event_unseen() {
    let mut ops = RecordingOps::new(true);
    ops.fail_send = true;
    let claim = completed_claim(telegram_sub("notify"));
    let mut counts = HashMap::new();
    assert_eq!(deliver(&claim, &ops, &mut counts), DeliverOutcome::Failed);
    let log = ops.log.lock().unwrap();
    assert_eq!(log.rewinds, 1);
    assert_eq!(log.advances, 0);
    assert!(log.ping_ids.is_empty());
    assert!(log.wakes.is_empty());
    drop(log);
    assert_eq!(counts.values().copied().next(), Some(1));

    let mut healthy = RecordingOps::new(true);
    let mut counts = HashMap::new();
    assert_eq!(deliver(&claim, &healthy, &mut counts), DeliverOutcome::Complete);
    assert_eq!(healthy.log.lock().unwrap().pings.len(), 1);
    assert!(counts.is_empty());
}

#[test]
fn suppressed_send_records_no_ping_checkpoint() {
    struct SuppressedOps(RecordingOps);
    impl NotifierOps for SuppressedOps {
        fn is_known_platform(&self, platform: &str) -> bool {
            self.0.is_known_platform(platform)
        }
        fn adapter_for(
            &self,
            platform: &str,
            sub: &Subscription,
            profile: Option<&str>,
        ) -> Option<AdapterHandle> {
            self.0.adapter_for(platform, sub, profile)
        }
        fn supports_push(&self, adapter: &AdapterHandle) -> bool {
            self.0.supports_push(adapter)
        }
        fn scope_id_for_chat(&self, chat_id: &str) -> Result<Option<String>, String> {
            self.0.scope_id_for_chat(chat_id)
        }
        fn profile_exists(&self, profile: &str) -> bool {
            self.0.profile_exists(profile)
        }
        fn warning_notifications_enabled(&self, platform: &str) -> bool {
            self.0.warning_notifications_enabled(platform)
        }
        fn multiplex_profiles(&self) -> bool {
            self.0.multiplex_profiles()
        }
        fn send_ping(
            &self,
            _adapter: &AdapterHandle,
            _sub: &Subscription,
            _text: &str,
            _metadata: &Value,
        ) -> Result<SendOutcome, String> {
            Ok(SendOutcome::Suppressed)
        }
        fn record_ping(&self, board: Option<&str>, sub: &Subscription, event_id: i64) {
            self.0.record_ping(board, sub, event_id)
        }
        fn deliver_artifacts(
            &self,
            adapter: &AdapterHandle,
            sub: &Subscription,
            event: &Event,
            task: Option<&Task>,
        ) -> Result<(), String> {
            self.0.deliver_artifacts(adapter, sub, event, task)
        }
        fn deliver_wake(&self, request: &WakeRequest) -> Result<(), WakeError> {
            self.0.deliver_wake(request)
        }
        fn rewind(&self, claim: &Claim) {
            self.0.rewind(claim)
        }
        fn advance(&self, claim: &Claim) {
            self.0.advance(claim)
        }
        fn unsubscribe(&self, claim: &Claim) {
            self.0.unsubscribe(claim)
        }
    }

    let ops = SuppressedOps(RecordingOps::new(true));
    let claim = completed_claim(telegram_sub("notify"));
    let mut counts = HashMap::new();
    assert_eq!(deliver(&claim, &ops, &mut counts), DeliverOutcome::Complete);
    let log = ops.0.log.lock().unwrap();
    assert!(log.pings.is_empty());
    assert!(log.ping_ids.is_empty());
    assert_eq!(log.advances, 1);
}
