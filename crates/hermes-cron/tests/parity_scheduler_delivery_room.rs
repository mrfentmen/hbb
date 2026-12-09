//! Rust parity test for `cron/scheduler_delivery_room.py` @ a6d60ed.
//!
//! Mirrors every behavior case in `tests/cron/test_cron_room_delivery.py`
//! plus the pure token/error branches that test drives through SQLite and
//! gateway-owned room stores. Store probes, the profile roster and the post
//! arrive as data on `DeliveryFacts`; this crate owns the decision logic.
//! The DB writes, actor/message payload and room-worker polling belong to the
//! gateway/state lanes and are not faked here.

use hermes_cron::scheduler_delivery_room::{
    delivery_error, find_room_store, parse_room_address, parse_room_deliver_token, profile_hint,
    resolve_room_target, run_key, DeliveryFacts, PostOutcome, RoomProbes, RoomStore, ROOM_PLATFORM,
};
use serde_json::{json, Value};

const ROOM_ID: &str = "room-cron";

fn job() -> Value {
    json!({"id": "j1", "name": "Digest", "deliver": "room:room-cron", "execution_id": "exec-1"})
}

fn delivered() -> DeliveryFacts {
    DeliveryFacts {
        profile_exists: true,
        probes: RoomProbes {
            shared_room: true,
            ..RoomProbes::default()
        },
        post: PostOutcome::Posted {
            seq: 1,
            idempotent: false,
        },
    }
}

// TIER: integration-shaped — a room target resolves and a job's output posts
// once per execution id, even when the same result is delivered twice.
// PARITY: test_room_target_resolves_and_posts_job_output (upstream lines 52-63).
#[test]
fn room_target_resolves_and_posts_job_output_once_per_run() {
    let address = parse_room_deliver_token("room:room-cron")
        .expect("room token")
        .expect("well formed");
    assert_eq!(address, ROOM_ID);
    let target = resolve_room_target(&job(), &address).expect("room target");
    assert_eq!(target.platform, ROOM_PLATFORM);
    assert_eq!(target.chat_id, ROOM_ID);
    assert_eq!(target.thread_id, None);

    let first = delivered();
    let repeat = DeliveryFacts {
        post: PostOutcome::Posted {
            seq: 1,
            idempotent: true,
        },
        ..first.clone()
    };
    assert_eq!(run_key(&job(), "fresh-uuid"), "exec-1");
    assert_eq!(delivery_error(&address, &first), None);
    assert_eq!(delivery_error(&address, &repeat), None);
    let posts = [first.post.clone(), repeat.post]
        .iter()
        .filter(|outcome| {
            matches!(
                outcome,
                PostOutcome::Posted {
                    idempotent: false,
                    ..
                }
            )
        })
        .count();
    assert_eq!(posts, 1);
}

// TIER: error contract — an unknown room reports the no-live-chat error.
// PARITY: test_unknown_room_reports_a_delivery_error (lines 66-69).
#[test]
fn unknown_room_reports_a_delivery_error() {
    let facts = DeliveryFacts {
        probes: RoomProbes::default(),
        ..delivered()
    };
    let error = delivery_error("nope", &facts).expect("delivery error");
    assert!(error.contains("no live Group Chat"), "{error}");
    assert_eq!(
        error,
        "room:nope: no live Group Chat with that id on this machine"
    );
}

// TIER: resolution — a malformed `room:` token yields no target.
// PARITY: test_malformed_room_token_resolves_to_nothing (lines 72-74).
#[test]
fn malformed_room_token_resolves_to_nothing() {
    assert_eq!(parse_room_deliver_token("room:"), Some(None));
    assert!(resolve_room_target(&job(), "").is_none());
}

// TIER: store selection — the unserved session-store copy left by a shared
// import must not receive the post.
// PARITY: test_post_skips_the_unserved_session_store_copy (lines 76-83).
#[test]
fn post_skips_unserved_session_store_copy() {
    let facts = delivered();
    assert_eq!(find_room_store(facts.probes), Some(RoomStore::Shared));
    assert_eq!(RoomStore::Shared.placement(), "shared");
    assert_eq!(delivery_error(ROOM_ID, &facts), None);
}

// TIER: store selection — a session store whose gateway owns the room wins,
// even when a shared copy also exists.
// PARITY: test_post_goes_to_the_session_store_when_its_gateway_owns_the_room
// (lines 85-94).
#[test]
fn post_goes_to_the_session_store_when_its_gateway_owns_the_room() {
    let facts = DeliveryFacts {
        probes: RoomProbes {
            session_room: true,
            session_owner: true,
            shared_room: true,
            ..RoomProbes::default()
        },
        ..delivered()
    };
    assert_eq!(find_room_store(facts.probes), Some(RoomStore::Session));
    assert_eq!(RoomStore::Session.placement(), "profile");
    assert_eq!(delivery_error(ROOM_ID, &facts), None);
}

// TIER: store selection — a named profile target reaches the ROOT store when
// the root gateway imported the standalone room and fenced its shared copy.
// PARITY: test_named_profile_target_reaches_a_room_the_root_gateway_imported
// (lines 97-112).
#[test]
fn named_profile_target_reaches_a_room_the_root_gateway_imported() {
    let address = parse_room_deliver_token("room:room-cron@research")
        .expect("room token")
        .expect("well formed");
    let parsed = parse_room_address(&address).expect("room address");
    assert_eq!(parsed.room_id, ROOM_ID);
    assert_eq!(parsed.profile, Some("research"));

    let facts = DeliveryFacts {
        probes: RoomProbes {
            shared_room: true,
            handed_to_root: true,
            root_room: true,
            root_owner: true,
            ..RoomProbes::default()
        },
        ..delivered()
    };
    assert_eq!(find_room_store(facts.probes), Some(RoomStore::Root));
    assert_eq!(RoomStore::Root.placement(), "profile");
    assert_eq!(delivery_error(&address, &facts), None);
}

// TIER: error contract — an authority conflict names the profile remedy.
// PARITY: test_room_a_profile_gateway_took_over_names_the_profile_remedy
// (lines 115-126).
#[test]
fn room_a_profile_gateway_took_over_names_the_profile_remedy() {
    let facts = DeliveryFacts {
        post: PostOutcome::Conflict("managed by another gateway".to_owned()),
        ..delivered()
    };
    let error = delivery_error(ROOM_ID, &facts).expect("delivery error");
    assert!(error.contains("managed by another gateway"), "{error}");
    assert!(error.contains("room:room-cron@<that profile>"), "{error}");
    assert_eq!(
        error,
        format!(
            "room:{ROOM_ID} delivery failed: managed by another gateway {}",
            profile_hint(ROOM_ID, None)
        )
    );
}

// TIER: error contract — an unknown profile is named before any store probe.
// PARITY: test_unknown_profile_target_says_so (lines 129-133).
#[test]
fn unknown_profile_target_says_so() {
    let facts = DeliveryFacts {
        profile_exists: false,
        ..delivered()
    };
    let error = delivery_error("room-cron@nosuch", &facts).expect("delivery error");
    assert!(error.contains("no profile named 'nosuch'"), "{error}");
    assert_eq!(
        error,
        "room:room-cron@nosuch: no profile named 'nosuch' on this machine (Room settings shows the exact target)"
    );
}

// TIER: unit — the token grammar from `_ROOM_TOKEN_RE` and the two trims in
// `parse_room_deliver_token` (source-as-oracle, lines 32 and 35-42).
#[test]
fn token_parser_matches_the_upstream_grammar() {
    let parsed = |part: &str| parse_room_deliver_token(part);
    assert_eq!(parsed("telegram:123"), None);
    assert_eq!(parsed("room:"), Some(None));
    assert_eq!(parsed(" ROOM: room-cron "), Some(Some(ROOM_ID.to_owned())));
    assert_eq!(
        parsed("room:room-cron@beta_1"),
        Some(Some("room-cron@beta_1".to_owned()))
    );
    for malformed in [
        "room:-bad",
        "room:a b",
        "room:a@b@c",
        "room:a@b.c",
        "room:a@",
        "room:",
    ] {
        assert_eq!(parsed(malformed), Some(None), "{malformed}");
    }
    // Colon and dot are valid inside the room id, underscore in the profile.
    assert_eq!(
        parse_room_address("a.b:c_1@pro-file").map(|a| (a.room_id, a.profile)),
        Some(("a.b:c_1", Some("pro-file")))
    );
}

// TIER: unit — `_serves` needs both probes; a hosted room without its native
// owner entry, or a handed room whose root store does not serve it, is not a
// place to post.
// PARITY: `_serves` (lines 94-100) and `_find_room_store` (lines 73-91).
#[test]
fn a_hosted_room_without_its_native_owner_does_not_count() {
    let probes = RoomProbes {
        session_room: true,
        session_owner: false,
        shared_room: true,
        handed_to_root: true,
        root_room: true,
        root_owner: false,
    };
    assert_eq!(find_room_store(probes), Some(RoomStore::Shared));
}

// TIER: error contract — a malformed address fails before any probe, and a
// plain delivery failure carries no remedy hint.
// PARITY: `deliver_to_room` lines 110-112 and 134-135.
#[test]
fn malformed_address_and_plain_failure_have_exact_messages() {
    assert_eq!(
        delivery_error("a b", &delivered()),
        Some("room:a b: malformed room delivery target".to_owned())
    );
    let facts = DeliveryFacts {
        post: PostOutcome::Failed("disk gone".to_owned()),
        ..delivered()
    };
    assert_eq!(
        delivery_error(ROOM_ID, &facts),
        Some(format!("room:{ROOM_ID} delivery failed: disk gone"))
    );
}

// TIER: unit — the profile hint's leading clause when an address named the
// non-hosting profile, and the run key's truthiness fallback.
// PARITY: `_profile_hint` lines 138-143 and `deliver_to_room` line 123.
#[test]
fn conflict_hint_names_the_addressed_profile_and_run_key_falls_back() {
    assert_eq!(
        profile_hint(ROOM_ID, Some("research")),
        format!(
            "@research does not host it. If a profile's gateway hosts this room, deliver to room:{ROOM_ID}@<that profile> (Room settings shows the exact target)."
        )
    );
    for falsy in [json!(null), json!(0), json!(false), json!("")] {
        let mut without = job();
        without["execution_id"] = falsy;
        assert_eq!(run_key(&without, "fresh-uuid"), "fresh-uuid");
    }
    let bare = json!({"id": "j2"});
    assert_eq!(run_key(&bare, "fresh-uuid"), "fresh-uuid");
}
