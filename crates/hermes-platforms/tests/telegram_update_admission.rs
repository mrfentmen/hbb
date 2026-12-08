//! Behavior contract for the port of
//! `plugins/platforms/telegram/update_admission.py` (pinned `a6d60ed`).
//!
//! Upstream drives PTB's async dispatch; the cases here drive the same claim and lane decisions
//! through their Rust seams. Receipts use real files under a temp Hermes home. No execution of
//! project tooling happens in this session; CI runs the executable gate (RULES §0.1/§4).

use hermes_platforms::telegram_update_admission::{
    field_names, lane_keys, max_concurrent_updates, receipt_path, Admission, Claim, ClaimRelease,
    LaneEntry, LaneKey, LaneScheduler, MessageLane, UpdateAdmission, RECEIPT_TTL_SECONDS, SEEN_CAP,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let sequence = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "hermes-tg-admission-{}-{sequence}-{tag}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn home(&self) -> PathBuf {
        self.0.clone()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs_f64()
}

fn service_update() -> Value {
    json!({
        "update_id": 10,
        "message": {
            "message_id": 472,
            "date": 1800000000,
            "chat": {"id": 42, "type": "private"},
            "from": {"id": 88, "is_bot": false, "first_name": "Human"},
            "text": "hello",
            "edit_date": false
        }
    })
}

fn unserved_update() -> Value {
    json!({
        "update_id": 77,
        "message": {
            "message_id": 473,
            "date": 1800000000,
            "chat": {"id": 42, "type": "private"},
            "from": {"id": 88, "is_bot": false, "first_name": "Human"},
            "new_chat_title": "Lunch club"
        }
    })
}

fn admitted(admission: &UpdateAdmission, bot: &str, id: i64, update: &Value) -> Claim {
    match admission.admit(bot, id, update) {
        Admission::Admitted(claim) => claim,
        Admission::Duplicate => panic!("update {id} should have been admitted"),
    }
}

#[test]
fn replay_is_dropped_but_every_dispatch_is_counted_and_a_served_update_is_receipted() {
    let home = Scratch::new("dedup");
    let admission = UpdateAdmission::new(home.home());
    let update = service_update();

    let claim = admitted(&admission, "111", 10, &update);
    assert_eq!(admission.inflight_update_ids(), vec!["111:10".to_owned()]);
    assert!(matches!(
        admission.admit("111", 10, &update),
        Admission::Duplicate
    ));

    claim.mark_completed();
    assert_eq!(claim.release(), ClaimRelease::Receipted);
    assert!(admission.inflight_update_ids().is_empty());
    assert!(admission.seen_update_ids().contains(&"111:10".to_owned()));
    assert!(matches!(
        admission.admit("111", 10, &update),
        Admission::Duplicate
    ));
    assert_eq!(admission.dispatched_total(), 3);

    let receipt: Value =
        serde_json::from_slice(&fs::read(receipt_path(&home.home(), "111")).unwrap()).unwrap();
    assert!(receipt["update_ids"]["10"].as_f64().unwrap() > 0.0);
}

#[test]
fn only_pre_handoff_failure_reopens_admission() {
    let home = Scratch::new("failure");
    let admission = UpdateAdmission::new(home.home());
    let update = service_update();

    let failed = admitted(&admission, "111", 10, &update);
    failed.mark_failed();
    assert_eq!(failed.release(), ClaimRelease::Failed);
    assert!(admission.seen_update_ids().is_empty());

    let retried = admitted(&admission, "111", 10, &update);
    let ClaimRelease::Unserved(line) = retried.release() else {
        panic!("a redelivery with no handler must be reported unserved");
    };
    assert!(line.contains("Update 10"));
    assert!(admission.seen_update_ids().is_empty());
}

#[test]
fn accepted_claim_keeps_its_receipt_even_when_a_task_fails_after_handoff() {
    let home = Scratch::new("handoff");
    let admission = UpdateAdmission::new(home.home());
    let update = service_update();

    let claim = admitted(&admission, "111", 10, &update);
    claim.accept();
    claim.mark_failed();
    assert_eq!(claim.release(), ClaimRelease::Receipted);
    assert!(matches!(
        admission.admit("111", 10, &update),
        Admission::Duplicate
    ));
}

#[test]
fn unserved_update_logs_field_names_only_and_can_be_redelivered() {
    let home = Scratch::new("unserved");
    let admission = UpdateAdmission::new(home.home());
    let update = unserved_update();
    let fields = field_names(&update);
    assert!(fields.contains("message(chat,date,from,message_id,new_chat_title)"));

    let claim = admitted(&admission, "111", 77, &update);
    let ClaimRelease::Unserved(line) = claim.release() else {
        panic!("an unserved update must not be receipted");
    };
    assert!(line.contains("Update 77"));
    assert!(line.contains(&fields));
    assert!(!line.contains("Lunch"));
    assert!(!line.contains("473"));
    assert!(!line.contains("88"));
    assert!(admission.seen_update_ids().is_empty());

    let replay = admitted(&admission, "111", 77, &update);
    replay.mark_completed();
    assert_eq!(replay.release(), ClaimRelease::Receipted);
}

#[test]
fn scheduled_tasks_pin_the_claim_until_their_owner_releases() {
    let home = Scratch::new("owners");
    let admission = UpdateAdmission::new(home.home());
    let update = service_update();

    let claim = admitted(&admission, "111", 10, &update);
    claim.add_owner();
    claim.mark_completed();
    assert_eq!(claim.release(), ClaimRelease::StillActive);
    assert_eq!(admission.inflight_update_ids(), vec!["111:10".to_owned()]);
    assert!(matches!(
        admission.admit("111", 10, &update),
        Admission::Duplicate
    ));

    assert_eq!(claim.release(), ClaimRelease::Receipted);
    assert_eq!(claim.release(), ClaimRelease::AlreadyReleased);
}

#[test]
fn receipts_survive_rebuild_and_are_scoped_to_bot_and_home() {
    let alpha = Scratch::new("alpha");
    let beta = Scratch::new("beta");
    let update = service_update();

    let first = UpdateAdmission::new(alpha.home());
    let claim = admitted(&first, "111", 10, &update);
    claim.mark_completed();
    assert_eq!(claim.release(), ClaimRelease::Receipted);

    let rebuilt = UpdateAdmission::new(alpha.home());
    assert!(matches!(
        rebuilt.admit("111", 10, &update),
        Admission::Duplicate
    ));
    let other_bot = admitted(&rebuilt, "222", 10, &update);
    other_bot.mark_completed();
    assert_eq!(other_bot.release(), ClaimRelease::Receipted);

    let other_home = UpdateAdmission::new(beta.home());
    let independent = admitted(&other_home, "111", 10, &update);
    independent.mark_completed();
    assert_eq!(independent.release(), ClaimRelease::Receipted);
}

#[test]
fn stale_invalid_and_corrupt_receipts_do_not_admit_or_block_updates() {
    let home = Scratch::new("receipts");
    let path = receipt_path(&home.home(), "111");
    let fresh = now();
    let stale = fresh - RECEIPT_TTL_SECONDS - 1.0;
    let seed = json!({"update_ids": {
        "10": stale, "20": "bad", "x": fresh, "-31": fresh
    }});
    fs::write(&path, seed.to_string()).unwrap();

    let admission = UpdateAdmission::new(home.home());
    for id in [10, 20] {
        let claim = admitted(&admission, "111", id, &service_update());
        claim.mark_completed();
        assert_eq!(claim.release(), ClaimRelease::Receipted);
    }
    let negative = admitted(&admission, "111", -31, &service_update());
    negative.mark_completed();
    assert_eq!(negative.release(), ClaimRelease::Receipted);
    let alphanumeric = admitted(&admission, "111", 77, &service_update());
    alphanumeric.mark_completed();
    alphanumeric.release();

    // Byte-order mark and a fresh id: the receipt still seeds a rebuilt adapter.
    fs::write(&path, format!("\u{feff}{}", json!({"update_ids": {"77": fresh}}))).unwrap();
    let with_bom = UpdateAdmission::new(home.home());
    assert!(matches!(
        with_bom.admit("111", 77, &service_update()),
        Admission::Duplicate
    ));

    fs::write(&path, "{not json").unwrap();
    let corrupt = UpdateAdmission::new(home.home());
    let retried = admitted(&corrupt, "111", 77, &service_update());
    retried.mark_completed();
    assert_eq!(retried.release(), ClaimRelease::Receipted);
}

#[test]
fn completed_history_is_bounded_even_when_receipts_are_seeded_from_disk() {
    let home = Scratch::new("cap");
    let path = receipt_path(&home.home(), "111");
    let base = now() - 3600.0;
    let mut ids = BTreeMap::new();
    for sequence in 0..(SEEN_CAP + 200) {
        ids.insert(sequence.to_string(), base + sequence as f64 * 0.001);
    }
    fs::write(&path, json!({"update_ids": ids}).to_string()).unwrap();

    let admission = UpdateAdmission::new(home.home());
    assert!(admission.seen_update_ids().len() <= SEEN_CAP);
    assert!(!admission.seen_update_ids().contains(&"0".to_owned()));
    let evicted = admitted(&admission, "111", 0, &service_update());
    evicted.mark_completed();
    assert_eq!(evicted.release(), ClaimRelease::Receipted);
    assert!(admission.seen_update_ids().len() <= SEEN_CAP);
}

#[test]
fn invalid_concurrency_config_falls_back_to_the_upstream_default() {
    assert_eq!(max_concurrent_updates(None), 32);
    assert_eq!(
        max_concurrent_updates(Some(&json!({"max_concurrent_updates": 7}))),
        7
    );
    assert_eq!(
        max_concurrent_updates(Some(&json!({"max_concurrent_updates": "7"}))),
        7
    );
    assert_eq!(
        max_concurrent_updates(Some(&json!({"max_concurrent_updates": 7.9}))),
        7
    );
    for bad in [json!(0), json!(-3), json!("lots")] {
        assert_eq!(
            max_concurrent_updates(Some(&json!({"max_concurrent_updates": bad}))),
            32
        );
    }
}

fn chat_lane(chat: i64) -> Vec<LaneKey> {
    lane_keys(&MessageLane {
        chat_id: Some(chat),
        is_topic_message: false,
        forum_topic_created: false,
        thread_id: None,
        adopted_topic: None,
    })
}

fn topic_lane(chat: i64, thread: i64) -> Vec<LaneKey> {
    lane_keys(&MessageLane {
        chat_id: Some(chat),
        is_topic_message: true,
        forum_topic_created: false,
        thread_id: Some(thread),
        adopted_topic: None,
    })
}

fn into_ticket(entry: LaneEntry) -> hermes_platforms::telegram_update_admission::LaneTicket {
    match entry {
        LaneEntry::Ready(ticket) | LaneEntry::Queued(ticket) => ticket,
    }
}

#[test]
fn only_real_topic_messages_split_off_a_topic_lane() {
    assert_eq!(topic_lane(42, 100), vec![LaneKey::Topic(42, "100".into())]);
    assert_eq!(chat_lane(42), vec![LaneKey::Chat(42)]);
    assert_eq!(
        lane_keys(&MessageLane {
            chat_id: Some(42),
            is_topic_message: false,
            forum_topic_created: false,
            thread_id: Some(77),
            adopted_topic: None,
        }),
        vec![LaneKey::Chat(42)]
    );
    assert_eq!(
        lane_keys(&MessageLane {
            chat_id: Some(42),
            is_topic_message: true,
            forum_topic_created: true,
            thread_id: Some(600),
            adopted_topic: None,
        }),
        vec![LaneKey::Chat(42)]
    );
    assert_eq!(
        lane_keys(&MessageLane {
            chat_id: Some(42),
            is_topic_message: true,
            forum_topic_created: false,
            thread_id: None,
            adopted_topic: Some("600".into()),
        }),
        vec![LaneKey::Chat(42), LaneKey::Topic(42, "600".into())]
    );
    assert!(lane_keys(&MessageLane {
        chat_id: None,
        is_topic_message: true,
        forum_topic_created: false,
        thread_id: Some(100),
        adopted_topic: None,
    })
    .is_empty());
}

#[test]
fn same_chat_fifo_holds_after_a_waiter_is_cancelled_and_other_chats_run() {
    let mut lanes = LaneScheduler::new();
    let a = into_ticket(lanes.enter(chat_lane(1)));
    let b = into_ticket(lanes.enter(chat_lane(1)));
    let c = into_ticket(lanes.enter(chat_lane(1)));
    let other = into_ticket(lanes.enter(chat_lane(2)));

    assert!(lanes.is_ready(&a));
    assert!(!lanes.is_ready(&b));
    assert!(!lanes.is_ready(&c));
    assert!(lanes.is_ready(&other));

    lanes.release(&a);
    assert!(lanes.is_ready(&b));
    assert!(!lanes.is_ready(&c));
    lanes.cancel(&b);
    assert!(lanes.is_ready(&c));
    lanes.release(&c);
    assert!(lanes.is_ready(&other));
}

#[test]
fn adopted_opener_holds_chat_and_topic_lanes_so_threaded_follow_up_waits() {
    let mut lanes = LaneScheduler::new();
    let opener = into_ticket(lanes.enter(vec![
        LaneKey::Chat(42),
        LaneKey::Topic(42, "600".into()),
    ]));
    let follow = into_ticket(lanes.enter(topic_lane(42, 600)));
    let other_topic = into_ticket(lanes.enter(topic_lane(42, 700)));

    assert!(lanes.is_ready(&opener));
    assert!(!lanes.is_ready(&follow));
    assert!(!lanes.is_ready(&other_topic)); // the chat lane is held by the opener

    lanes.release(&opener);
    assert!(lanes.is_ready(&follow));
    assert!(!lanes.is_ready(&other_topic));
    lanes.release(&follow);
    assert!(lanes.is_ready(&other_topic));
}
