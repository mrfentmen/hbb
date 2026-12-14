//! Parity oracles for `tools/bot_mode_dm.py` @ a6d60ed (shim onto
//! `bots/dm_delivery.py`) and its upstream tests
//! (`tests/tools/test_bot_mode_dm.py` plus the `test_bot_mode_dm_*.py`
//! siblings).

use std::collections::{HashMap, HashSet};

use hermes_tools::bot_mode_dm::{
    alias_forms, bare_peer_collision, delivery_id_for_path_str, dm_signature, error_payload,
    format_dm_body, handle_for_profile, is_bare_peer_shape, is_local_target_shape,
    live_intent_file, local_claims, parse_peer_target, parse_runner_argv, profile_for_handle,
    resolve_local_name, validate_message, LIVE_WAIT_MAX_SECONDS, LIVE_WAIT_SECONDS,
    MESSAGE_MAX_CHARS, REPLY_COMPLETION_CHARS, RunnerMode,
};

fn roster(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

fn aliases(pairs: &[(&str, &[&str])]) -> HashMap<String, HashSet<String>> {
    pairs
        .iter()
        .map(|(form, ids)| {
            (
                form.to_string(),
                ids.iter().map(|id| id.to_string()).collect(),
            )
        })
        .collect()
}

#[test]
fn size_caps_match_upstream() {
    // dm_delivery.py: MESSAGE_MAX_CHARS = 16000, REPLY_COMPLETION_CHARS =
    // MESSAGE_MAX_CHARS + 2000, waits 300s / 30min.
    assert_eq!(MESSAGE_MAX_CHARS, 16000);
    assert_eq!(REPLY_COMPLETION_CHARS, 18000);
    assert_eq!(LIVE_WAIT_SECONDS, 300);
    assert_eq!(LIVE_WAIT_MAX_SECONDS, 1800);
}

#[test]
fn default_profile_answers_to_hermes_until_reserved() {
    let r = roster(&["default", "coder"]);
    assert_eq!(handle_for_profile("default", &r), "hermes");
    assert_eq!(handle_for_profile("coder", &r), "coder");
    // A pre-reservation `profiles/hermes` keeps @hermes; default is @default.
    let r = roster(&["default", "hermes"]);
    assert_eq!(handle_for_profile("default", &r), "default");
    assert_eq!(profile_for_handle("hermes", &r), "hermes");
    assert_eq!(profile_for_handle("hermes", &roster(&["default"])), "default");
}

#[test]
fn alias_forms_mirror_desktop_mention_forms() {
    // "Dr. Foo" → slug `dr-foo` (what autocomplete inserts) + `drfoo`.
    assert_eq!(
        alias_forms("Dr. Foo"),
        HashSet::from(["dr-foo".to_string(), "drfoo".to_string()])
    );
    assert_eq!(
        alias_forms("@scribe"),
        HashSet::from(["scribe".to_string()])
    );
    // Reserved tokens never become aliases: a bot titled "Hermes" cannot
    // hijack @hermes.
    assert!(alias_forms("Hermes").is_empty());
    assert!(alias_forms("all").is_empty());
    assert!(alias_forms("").is_empty());
    assert!(alias_forms("!!!").is_empty());
}

#[test]
fn peer_target_shape_is_lowercase_peer_only() {
    assert_eq!(
        parse_peer_target("spark/researcher"),
        Some(("spark".to_string(), "researcher".to_string()))
    );
    assert_eq!(
        parse_peer_target("ops"),
        None,
        "bare names are not peer routes"
    );
    // Peer names are lowercase (`hermes peer` normalizes them).
    assert_eq!(parse_peer_target("Spark/researcher"), None);
    assert_eq!(parse_peer_target("spark/Researcher").map(|p| p.1), Some("Researcher".to_string()));
    assert_eq!(parse_peer_target("spark/"), None);
    assert_eq!(parse_peer_target("/researcher"), None);
    assert_eq!(parse_peer_target(&("a".repeat(65) + "/x")), None);
    assert_eq!(parse_peer_target(""), None);
    assert!(is_bare_peer_shape("ops"));
    assert!(!is_bare_peer_shape("Ops"));
    assert!(!is_bare_peer_shape(""));
}

#[test]
fn local_shape_admits_folder_ids_and_rejects_ambient_text() {
    assert!(is_local_target_shape("researcher"));
    assert!(is_local_target_shape("dr-foo"));
    assert!(!is_local_target_shape(""));
    assert!(!is_local_target_shape("has space"));
    assert!(!is_local_target_shape("a@b"));
    assert!(!is_local_target_shape(&"a".repeat(65)));
}

#[test]
fn exact_folder_id_wins_over_friendly_names() {
    let r = roster(&["default", "ops"]);
    // `hermes` names the default profile while nothing reserves it.
    assert_eq!(
        resolve_local_name("hermes", &r, None),
        Some("default".to_string())
    );
    assert_eq!(
        resolve_local_name("OPS", &r, None),
        Some("ops".to_string())
    );
    assert_eq!(resolve_local_name("ghost", &r, None), None);
}

#[test]
fn friendly_names_resolve_and_ambiguity_fails_closed() {
    let r = roster(&["writer", "foo", "builder"]);
    let map = aliases(&[
        ("scribe", &["writer"]),
        ("dr-foo", &["foo"]),
        ("drfoo", &["foo"]),
        ("builder", &["builder"]),
    ]);
    assert_eq!(
        resolve_local_name("Scribe", &r, Some(&map)),
        Some("writer".to_string())
    );
    assert_eq!(
        resolve_local_name("@scribe", &r, Some(&map)),
        Some("writer".to_string())
    );
    assert_eq!(
        resolve_local_name("Dr. Foo", &r, Some(&map)),
        Some("foo".to_string())
    );
    // Two bots titled the same: the DM must not land on whichever sorts
    // first (#100671).
    let r = roster(&["aaa", "bbb"]);
    let map = aliases(&[("scribe", &["aaa", "bbb"])]);
    assert_eq!(resolve_local_name("Scribe", &r, Some(&map)), None);
    // ...but the collision is still counted, so the peer route is refused.
    assert_eq!(
        local_claims("scribe", &r, &map),
        HashSet::from(["aaa".to_string(), "bbb".to_string()])
    );
}

#[test]
fn bare_peer_name_shadowing_a_local_teammate_is_ambiguous() {
    // #145241: the peer route crosses an identity boundary the caller never
    // chose, so neither side may take it silently.
    let r = roster(&["ops"]);
    let peers = roster(&["ops"]);
    let map = aliases(&[]);
    let claims = bare_peer_collision("ops", "default", &r, &map, &peers)
        .expect("collision must be reported");
    assert_eq!(claims, HashSet::from(["ops".to_string()]));
    // A collision with only the caller's own profile stays peer-bound:
    // local delivery to yourself is refused anyway.
    assert_eq!(
        bare_peer_collision("ops", "ops", &r, &map, &peers),
        None
    );
    // No local collision: the peer route stands.
    let r = roster(&["researcher"]);
    assert_eq!(
        bare_peer_collision("ops", "default", &r, &map, &peers),
        None
    );
    // The explicit `<peer>/<agent>` form is never a bare-name collision.
    assert_eq!(
        bare_peer_collision("ops/researcher", "default", &r, &map, &peers),
        None
    );
}

#[test]
fn empty_and_oversized_bodies_are_refused() {
    assert!(validate_message("hi").is_ok());
    assert!(validate_message("  ").is_err());
    assert!(validate_message("").is_err());
    assert!(validate_message(&"x".repeat(MESSAGE_MAX_CHARS)).is_ok());
    assert!(validate_message(&"x".repeat(MESSAGE_MAX_CHARS + 1)).is_err());
}

#[test]
fn admitted_body_carries_the_human_facing_signature() {
    assert_eq!(
        dm_signature("hermes", "hermes"),
        "Message from 🤖 hermes (@hermes): "
    );
    assert_eq!(
        dm_signature("Maia", "hermes"),
        "Message from 🤖 Maia (@hermes): "
    );
    let body = format_dm_body("coder", "coder", "hi $(not shell)");
    assert_eq!(body, "Message from 🤖 coder (@coder): hi $(not shell)");
}

#[test]
fn delivery_id_is_sha256_hex_of_the_resolved_path() {
    // hashlib.sha256(b"abc").hexdigest().
    assert_eq!(
        delivery_id_for_path_str("abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let a = delivery_id_for_path_str("/tmp/hermes-dm/dm-1.txt");
    let b = delivery_id_for_path_str("/tmp/hermes-dm/dm-2.txt");
    assert_eq!(a.len(), 64);
    assert_ne!(a, b, "one id per DM file, so retries correlate");
}

#[test]
fn live_intent_is_pinned_beside_the_dm_file() {
    assert_eq!(
        live_intent_file("/tmp/dm-1.txt"),
        "/tmp/dm-1.txt.live.json"
    );
}

#[test]
fn runner_argv_splits_author_mode_file_and_transport() {
    let args = ["--run-delivery", "query-file", "/tmp/dm.txt", "hermes", "-p", "researcher"]
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>();
    let parsed = parse_runner_argv(&args).expect("well-formed runner argv");
    assert_eq!(parsed.author_json, None);
    assert_eq!(parsed.mode, RunnerMode::QueryFile);
    assert_eq!(parsed.dm_file, "/tmp/dm.txt");
    assert_eq!(parsed.argv, ["hermes", "-p", "researcher"]);

    let author = r#"{"id":"bot:default","name":"hermes","is_bot":true}"#;
    let args = ["--run-delivery", "--author", author, "stdin", "/tmp/dm.txt", "hermes"]
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>();
    let parsed = parse_runner_argv(&args).expect("author form parses");
    assert_eq!(parsed.author_json.as_deref(), Some(author));
    assert_eq!(parsed.mode, RunnerMode::Stdin);

    // Malformed: no marker, dangling --author, bad mode, missing file.
    for bad in [
        vec!["query-file", "/tmp/dm.txt"],
        vec!["--run-delivery", "--author"],
        vec!["--run-delivery", "bogus", "/tmp/dm.txt"],
        vec!["--run-delivery", "stdin"],
    ] {
        let args = bad.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(parse_runner_argv(&args), None, "malformed: {bad:?}");
    }
}

#[test]
fn error_envelope_names_the_roster_and_peers() {
    let payload: serde_json::Value = serde_json::from_str(&error_payload(
        "No teammate named 'x' on this install.",
        Some(&roster(&["researcher", "coder"])),
        Some(&roster(&["spark"])),
        None,
    ))
    .expect("valid JSON envelope");
    assert_eq!(
        payload["error"],
        "No teammate named 'x' on this install."
    );
    assert_eq!(payload["teammates"].as_array().unwrap().len(), 2);
    assert_eq!(payload["peers"][0], "spark");

    let payload: serde_json::Value = serde_json::from_str(&error_payload(
        "offline",
        None,
        None,
        Some("runtime_unavailable"),
    ))
    .expect("valid JSON envelope");
    assert_eq!(payload["reason"], "runtime_unavailable");
    assert!(payload.get("teammates").is_none());
}
