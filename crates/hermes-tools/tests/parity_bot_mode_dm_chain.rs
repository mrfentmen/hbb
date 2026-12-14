//! Parity oracles for `bots/dm_chain.py` @ a6d60ed, reached through the
//! `tools/bot_mode_dm_chain.py` shim.
//! Upstream behavior is asserted in
//! `tests/tools/test_bot_mode_dm_chain.py`: recipient identities keyed by
//! the turn-author id, peer replies keyed as the peer's author id,
//! notify-only replies, and released no-sends.

use std::collections::{HashMap, HashSet};

use hermes_tools::bot_mode_dm_chain::{
    bot_author_id, chain_envelope, definitely_not_sent, failed_releases, is_known_peer,
    normalize_target, parse_peer_target, peer_key, peer_url_host, plan_dispatch, recipient_key,
    single_target_wake, AckStatus, RecipientLookups, RelayRow, TurnAuthor, NO_REPLY_MARKER,
};

fn lookups<'a>(
    peers: &'a [String],
    me: &'a str,
    peer_key: Option<String>,
    relay_row_at: Option<&'a RelayRow>,
    local: Option<&'a str>,
    relay_row_any: Option<&'a RelayRow>,
) -> RecipientLookups<'a> {
    RecipientLookups {
        peers,
        me,
        peer_key,
        relay_row_at,
        local,
        relay_row_any,
    }
}

#[test]
fn recipients_are_keyed_by_the_identity_their_turns_carry() {
    let peers = vec!["peer-a".to_string(), "peer-b".to_string()];
    let relay = RelayRow::new("ops", "mini");
    // `@hermes` is the default bot: local folder id `default`.
    let lk = lookups(&peers, "researcher", None, None, Some("default"), None);
    assert_eq!(recipient_key("hermes", &lk), "bot:default");
    assert_eq!(recipient_key("@default", &lk), "bot:default");
    // Two peers' same-named agents stay two recipients.
    let ka = recipient_key(
        "peer-a/worker",
        &lookups(
            &peers,
            "researcher",
            Some(peer_key("peer-a", "worker", None, "")),
            None,
            None,
            None,
        ),
    );
    let kb = recipient_key(
        "peer-b/worker",
        &lookups(
            &peers,
            "researcher",
            Some(peer_key("peer-b", "worker", None, "")),
            None,
            None,
            None,
        ),
    );
    assert_eq!(ka, "peer:peer-a/worker");
    assert_eq!(kb, "peer:peer-b/worker");
    assert_ne!(ka, kb);
    // A relay row is `bot:<connection>/<profile>`, bare or qualified.
    let bare = lookups(&[], "researcher", None, None, None, Some(&relay));
    assert_eq!(recipient_key("ops", &bare), "bot:mini/ops");
    let qualified = lookups(&[], "researcher", None, Some(&relay), None, Some(&relay));
    assert_eq!(recipient_key("ops@mini", &qualified), "bot:mini/ops");
}

#[test]
fn peer_reply_is_keyed_as_the_peer_author_id() {
    let author = TurnAuthor {
        id: "bot:spark/default".to_string(),
        is_bot: true,
    };
    let host = peer_url_host("http://spark:8080/path");
    assert_eq!(
        peer_key("spark", "default", Some(&author), &host),
        "bot:spark/default"
    );
    assert_eq!(
        peer_key("spark", "other", Some(&author), &host),
        "peer:spark/other"
    );
    // Non-bot authors and unknown hosts never masquerade as the peer.
    let human = TurnAuthor {
        id: "bot:spark/default".to_string(),
        is_bot: false,
    };
    assert_eq!(
        peer_key("spark", "default", Some(&human), &host),
        "peer:spark/default"
    );
    assert_eq!(peer_key("spark", "default", None, &host), "peer:spark/default");
    assert_eq!(
        peer_key("spark", "default", Some(&author), "other-host"),
        "peer:spark/default"
    );
}

#[test]
fn local_self_falls_through_to_relay_or_unresolved() {
    let peers: Vec<String> = vec![];
    // Messaging yourself never resolves locally.
    let relay = RelayRow::new("default", "mini");
    let lk = lookups(&peers, "default", None, None, Some("default"), Some(&relay));
    assert_eq!(recipient_key("default", &lk), "bot:mini/default");
    let bare_self = lookups(&peers, "default", None, None, Some("default"), None);
    assert_eq!(recipient_key("default", &bare_self), "unresolved:default");
}

#[test]
fn target_normalization_and_peer_shapes() {
    assert_eq!(normalize_target("  @@Ops@Mini  "), "Ops@Mini");
    assert_eq!(bot_author_id("default", None), "bot:default");
    assert_eq!(
        bot_author_id("ops", Some("mini")),
        "bot:mini/ops"
    );
    assert_eq!(bot_author_id("ops", Some("  ")), "bot:ops");
    assert_eq!(
        parse_peer_target("peer-a/worker"),
        Some(("peer-a".to_string(), "worker".to_string()))
    );
    assert!(parse_peer_target("Peer/worker").is_none());
    assert!(parse_peer_target("peer-a/").is_none());
    assert!(parse_peer_target("bare").is_none());
    assert!(parse_peer_target("a/b/c").is_none());
    assert!(is_known_peer("Spark", &["spark".to_string()]));
    assert!(!is_known_peer("spark", &[]));
    assert_eq!(peer_url_host("http://spark:8080/x"), "spark");
    assert_eq!(peer_url_host("https://Example.COM:443/"), "example.com");
    assert_eq!(peer_url_host(""), "");
    assert_eq!(NO_REPLY_MARKER, "[no reply needed]");
}

#[test]
fn definite_no_send_hands_its_ask_back() {
    assert!(definitely_not_sent(true, None));
    assert!(definitely_not_sent(true, Some("failed")));
    assert!(!definitely_not_sent(true, Some("queued")));
    assert!(!definitely_not_sent(true, Some("ambiguous")));
    assert!(!definitely_not_sent(false, None));
    assert!(!definitely_not_sent(false, Some("failed")));

    let acks = vec![
        AckStatus {
            key: "k1".to_string(),
            has_error: true,
            status: None,
        },
        AckStatus {
            key: "k2".to_string(),
            has_error: true,
            status: Some("queued".to_string()),
        },
        AckStatus {
            key: "k3".to_string(),
            has_error: false,
            status: None,
        },
    ];
    assert_eq!(failed_releases(&acks), vec!["k1".to_string()]);
}

#[test]
fn send_gated_partitions_targets_and_picks_wake() {
    let targets = vec!["a".to_string(), "b".to_string(), "c".to_string()];
    let keys = vec![
        "ka".to_string(),
        "kb".to_string(),
        "kc".to_string(),
    ];
    let refused: HashMap<String, String> = [("ka".to_string(), "nope".to_string())].into();
    let notify: HashSet<String> = ["kb".to_string()].into();
    let plan = plan_dispatch(&targets, &keys, &refused, &notify, true);
    assert_eq!(plan.refused, vec![("a".to_string(), "ka".to_string())]);
    assert_eq!(plan.notify_only, vec![("b".to_string(), "kb".to_string())]);
    assert_eq!(plan.normal, vec![("c".to_string(), "kc".to_string())]);
    // Without `reply`, notify-only candidates ride the normal path.
    let plan = plan_dispatch(&targets, &keys, &refused, &notify, false);
    assert!(plan.notify_only.is_empty());
    assert_eq!(plan.normal.len(), 2);

    assert_eq!(single_target_wake(true, true), "none");
    assert_eq!(single_target_wake(false, false), "none");
    assert_eq!(single_target_wake(false, true), "notify");

    assert!(chain_envelope(1).is_empty());
    assert_eq!(chain_envelope(2).get("hops"), Some(&2));
}
