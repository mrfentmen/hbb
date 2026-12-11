//! Parity oracles for `tools/bot_relay.py` @ a6d60ed (34 LOC shim) which
//! forwards to `bots/relay.py` @ a6d60ed. Mirrors
//! `tests/tools/test_bot_relay.py` (812 LOC): roster validation, target
//! resolution (including ambiguity), outbox claim atomicity, reply write
//! validation, budget ordering, offline fail-fast, drain TTL, oldest-first
//! delivery, replay precedence, pre-upgrade settle, and delivery-turn authors.

use hermes_tools::bot_relay::{
    self, ResolveOutcome, RosterRow, DELIVERY_TIMEOUT, DESKTOP_DELIVER_SETTLEMENT_MARGIN_SECONDS,
    DESKTOP_DELIVER_TIMEOUT_SECONDS, QUEUED_EXPIRED, REOFFER_AFTER_SECONDS, REPLY_WAIT_SECONDS,
    ROSTER_FRESH_SECONDS, STALE_AFTER_SECONDS, TURN_ATTEMPT_TIMEOUT_SECONDS, TURN_MAX_ATTEMPTS,
    TURN_WAIT_SECONDS_FALLBACK, UNKNOWN,
};
use serde_json::json;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

fn rows_value() -> Vec<serde_json::Value> {
    vec![
        json!({
            "profile": "default",
            "handle": "hermes",
            "connection_id": "cloud-1",
            "connection_label": "Hermes Cloud",
            "title": "Moxie",
            "description": "Main cloud agent",
        }),
        json!({
            "profile": "researcher",
            "handle": "researcher",
            "connection_id": "ssh-vps",
            "connection_label": "VPS",
        }),
    ]
}

fn target(conn: &str, profile: &str, handle: &str) -> RosterRow {
    RosterRow {
        profile: profile.to_string(),
        handle: handle.to_string(),
        connection_id: conn.to_string(),
        connection_label: String::new(),
        title: String::new(),
        description: String::new(),
        online: None,
    }
}

fn set_mtime(path: &Path, secs_ago: f64) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let t = now - secs_ago;
    let secs = t as u64;
    let nanos = ((t - secs as f64) * 1e9) as u32;
    let time = std::time::SystemTime::UNIX_EPOCH
        + std::time::Duration::new(secs, nanos);
    let _ = filetime_set(path, time);
}

#[cfg(unix)]
fn filetime_set(path: &Path, time: std::time::SystemTime) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    use std::ffi::CString;
    let c = CString::new(path.as_os_str().as_bytes()).unwrap();
    let duration = time.duration_since(std::time::UNIX_EPOCH).unwrap();
    let ts = libc::timespec {
        tv_sec: duration.as_secs() as libc::time_t,
        tv_nsec: duration.subsec_nanos() as _,
    };
    let times = [ts, ts];
    let rc = unsafe { libc::utimensat(libc::AT_FDCWD, c.as_ptr(), times.as_ptr(), 0) };
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(unix))]
fn filetime_set(_path: &Path, _time: std::time::SystemTime) -> std::io::Result<()> {
    Ok(())
}

#[test]
fn waiter_outlives_the_desktop_deliver_deadline() {
    let live_hold = TURN_WAIT_SECONDS_FALLBACK
        + TURN_ATTEMPT_TIMEOUT_SECONDS * TURN_MAX_ATTEMPTS;
    let desktop_budget = live_hold + DESKTOP_DELIVER_SETTLEMENT_MARGIN_SECONDS;
    assert_eq!(DESKTOP_DELIVER_TIMEOUT_SECONDS, desktop_budget);
    assert!(REOFFER_AFTER_SECONDS > desktop_budget);
    assert!(REOFFER_AFTER_SECONDS > live_hold);
    assert!(REPLY_WAIT_SECONDS > REOFFER_AFTER_SECONDS + desktop_budget);
}

#[test]
fn roster_roundtrip_and_validation() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let mut input = rows_value();
    input.push(json!({"profile": "", "handle": "x", "connection_id": "c"}));
    input.push(json!({"profile": "bad name!", "connection_id": "c"}));
    input.push(json!("not-a-dict"));
    input.push(json!({"profile": "default", "handle": "hermes", "connection_id": "cloud-1"}));
    let count = bot_relay::write_remote_roster(root, &input);
    assert_eq!(count, 2);
    let back = bot_relay::read_remote_roster(root);
    assert_eq!(back.len(), 2);
    assert_eq!(back[0].profile, "default");
    assert_eq!(back[1].profile, "researcher");
    assert_eq!(back[0].title, "Moxie");
}

#[test]
fn roster_read_missing_and_corrupt() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    assert!(bot_relay::read_remote_roster(root).is_empty());
    let base = bot_relay::relay_root(root);
    fs::create_dir_all(&base).expect("mkdir");
    fs::write(base.join(bot_relay::ROSTER_FILE), "{corrupt").expect("write");
    assert!(bot_relay::read_remote_roster(root).is_empty());
}

#[test]
fn resolve_remote_target_forms() {
    let tmp = tempfile::tempdir().expect("tempdir");
    bot_relay::write_remote_roster(tmp.path(), &rows_value());
    let roster = bot_relay::read_remote_roster(tmp.path());
    match bot_relay::resolve_remote_target("researcher", &roster) {
        ResolveOutcome::Found(r) => assert_eq!(r.connection_id, "ssh-vps"),
        other => panic!("unexpected {other:?}"),
    }
    match bot_relay::resolve_remote_target("@hermes", &roster) {
        ResolveOutcome::Found(r) => assert_eq!(r.profile, "default"),
        other => panic!("unexpected {other:?}"),
    }
    match bot_relay::resolve_remote_target("default", &roster) {
        ResolveOutcome::Found(r) => assert_eq!(r.connection_id, "cloud-1"),
        other => panic!("unexpected {other:?}"),
    }
    match bot_relay::resolve_remote_target("hermes@cloud-1", &roster) {
        ResolveOutcome::Found(r) => assert_eq!(r.profile, "default"),
        other => panic!("unexpected {other:?}"),
    }
    match bot_relay::resolve_remote_target("default@cloud-1", &roster) {
        ResolveOutcome::Found(r) => assert_eq!(r.profile, "default"),
        other => panic!("unexpected {other:?}"),
    }
    assert!(matches!(
        bot_relay::resolve_remote_target("hermes@nope", &roster),
        ResolveOutcome::Missing
    ));
    assert!(matches!(
        bot_relay::resolve_remote_target("ghost", &roster),
        ResolveOutcome::Missing
    ));
}

#[test]
fn resolve_ambiguous_handle_across_connections() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut input = rows_value();
    input.push(json!({"profile": "researcher", "handle": "researcher", "connection_id": "cloud-1"}));
    bot_relay::write_remote_roster(tmp.path(), &input);
    let roster = bot_relay::read_remote_roster(tmp.path());
    assert!(matches!(
        bot_relay::resolve_remote_target("researcher", &roster),
        ResolveOutcome::Ambiguous
    ));
    match bot_relay::resolve_remote_target("researcher@ssh-vps", &roster) {
        ResolveOutcome::Found(r) => assert_eq!(r.connection_id, "ssh-vps"),
        other => panic!("unexpected {other:?}"),
    }
    let forms = bot_relay::remote_target_forms(&roster, &HashSet::new());
    assert!(forms.contains(&"researcher@ssh-vps".to_string()));
    assert!(forms.contains(&"researcher@cloud-1".to_string()));
    assert!(forms.contains(&"hermes".to_string()));
}

#[test]
fn enqueue_claim_replays_exact_identity_until_reply() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    bot_relay::write_remote_roster(root, &rows_value());
    let roster = bot_relay::read_remote_roster(root);
    let ResolveOutcome::Found(target) =
        bot_relay::resolve_remote_target("researcher", &roster)
    else {
        panic!("target missing");
    };
    let env = bot_relay::enqueue_envelope(root, &target, "hi", "work", "work")
        .expect("enqueue");
    assert_eq!(env.id.len(), 32);
    assert!(env.id.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    let claimed = bot_relay::claim_pending_envelopes(root);
    assert_eq!(claimed.iter().map(|e| &e.id).collect::<Vec<_>>(), vec![&env.id]);
    assert_eq!(claimed[0].target_connection, "ssh-vps");
    assert_eq!(claimed[0].message, "hi");
    assert_eq!(bot_relay::claim_pending_envelopes(root), claimed);
    bot_relay::write_reply(root, &env.id, "done", "", "").expect("reply");
    assert!(bot_relay::claim_pending_envelopes(root).is_empty());
}

#[test]
fn claim_skips_non_dict_envelope() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    bot_relay::write_remote_roster(root, &rows_value());
    let roster = bot_relay::read_remote_roster(root);
    let ResolveOutcome::Found(target) =
        bot_relay::resolve_remote_target("researcher", &roster)
    else {
        panic!("target missing");
    };
    let env = bot_relay::enqueue_envelope(root, &target, "hi", "work", "work")
        .expect("enqueue");
    let base = bot_relay::relay_root(root);
    let bad = base.join(bot_relay::OUTBOX_DIR).join(format!("{}.json", "9".repeat(32)));
    fs::write(&bad, "\"not an envelope\"").expect("write bad");
    let claimed = bot_relay::claim_pending_envelopes(root);
    assert_eq!(claimed.iter().map(|e| &e.id).collect::<Vec<_>>(), vec![&env.id]);
    assert!(!bad.exists());
    assert!(base.join(bot_relay::CLAIMED_DIR).join(bad.file_name().unwrap()).exists());
}

#[test]
fn write_reply_validates_envelope_id() {
    let tmp = tempfile::tempdir().expect("tempdir");
    assert!(bot_relay::write_reply(tmp.path(), "../../etc/passwd", "x", "", "").is_err());
    let path = bot_relay::write_reply(tmp.path(), &"a".repeat(32), "pong", "", "")
        .expect("reply");
    let data: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).expect("read")).expect("json");
    assert_eq!(data["reply"], "pong");
    assert_eq!(data["error"], "");
}

#[test]
fn write_reply_keeps_first_settled_reply() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let id = "a".repeat(32);
    let first =
        bot_relay::write_reply(tmp.path(), &id, "the answer", "", "").expect("first");
    let second = bot_relay::write_reply(tmp.path(), &id, "", "target busy", "target_busy")
        .expect("second");
    assert_eq!(second, first);
    let data: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&first).expect("read")).expect("json");
    assert_eq!(data["reply"], "the answer");
    assert_eq!(data["error"], "");
    assert_eq!(data["reason"], "");
}

#[test]
fn write_reply_reason_passthrough_and_classification() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = bot_relay::write_reply(
        tmp.path(),
        &"c".repeat(32),
        "",
        "boom",
        DELIVERY_TIMEOUT,
    )
    .expect("reply");
    let data: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).expect("read")).expect("json");
    assert_eq!(data["reason"], DELIVERY_TIMEOUT);
    assert_eq!(data["error"], "boom");
    let path = bot_relay::write_reply(
        tmp.path(),
        &"d".repeat(32),
        "",
        "Error code: 429 - rate limit",
        "",
    )
    .expect("reply");
    let data: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).expect("read")).expect("json");
    assert_eq!(data["reason"], "provider_rate_limit");
    let path = bot_relay::write_reply(tmp.path(), &"e".repeat(32), "ok", "", "")
        .expect("reply");
    let data: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).expect("read")).expect("json");
    assert_eq!(data["reason"], "");
    assert_eq!(data["reply"], "ok");
}

#[test]
fn waiter_is_runner_entrypoint_without_inline_code() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let id = "b".repeat(32);
    let cmd = bot_relay::waiter_command(
        tmp.path(),
        &id,
        "researcher",
        "ssh-vps",
        "/tmp/dm_delivery_runner.py",
    );
    assert!(!cmd.split_whitespace().any(|p| p == "-c"));
    assert!(cmd.contains("dm_delivery_runner.py"));
    assert!(cmd.contains("--wait-reply"));
    assert!(cmd.contains(&format!("{id}.json")));
    assert!(cmd.contains("@researcher on ssh-vps"));
    assert!(cmd.contains(&REPLY_WAIT_SECONDS.to_string()));
}

#[test]
fn roster_rejects_connection_id_outside_handle_charset() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let bad = vec![
        json!({"profile": "researcher", "handle": "researcher", "connection_id": "vps'); print(1)"}),
        json!({"profile": "researcher", "handle": "researcher", "connection_id": "foo'bar"}),
        json!({"profile": "researcher", "handle": "researcher", "connection_id": "ssh vps"}),
        json!({"profile": "researcher", "handle": "researcher", "connection_id": "a".repeat(65)}),
    ];
    assert_eq!(bot_relay::write_remote_roster(tmp.path(), &bad), 0);
    let good = vec![json!({"profile": "researcher", "handle": "researcher", "connection_id": "ssh-vps"})];
    assert_eq!(bot_relay::write_remote_roster(tmp.path(), &good), 1);
}

#[test]
fn enqueue_fails_fast_when_row_explicitly_offline() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    bot_relay::write_remote_roster(
        root,
        &[json!({"profile": "scout", "handle": "scout", "connection_id": "cloud-1", "online": false})],
    );
    let roster = bot_relay::read_remote_roster(root);
    assert_eq!(roster[0].online, Some(false));
    let err = bot_relay::enqueue_envelope(root, &roster[0], "hi", "default", "hermes")
        .expect_err("must refuse");
    assert_eq!(err.reason, "runtime_offline");
    assert!(err.message.contains("offline"));
    let outdir = bot_relay::relay_root(root).join(bot_relay::OUTBOX_DIR);
    let empty = !outdir.exists()
        || fs::read_dir(&outdir).map(|mut d| d.next().is_none()).unwrap_or(true);
    assert!(empty);
}

#[test]
fn enqueue_fails_fast_when_target_absent_from_fresh_roster() {
    let tmp = tempfile::tempdir().expect("tempdir");
    bot_relay::write_remote_roster(tmp.path(), &rows_value());
    let err = bot_relay::enqueue_envelope(
        tmp.path(),
        &target("cloud-1", "scout", "scout"),
        "hi",
        "default",
        "hermes",
    )
    .expect_err("must refuse");
    assert_eq!(err.reason, "runtime_offline");
}

#[test]
fn enqueue_fails_open_when_liveness_unknown() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let env = bot_relay::enqueue_envelope(root, &target("cloud-1", "scout", "scout"), "hi", "default", "hermes")
        .expect("unknown enqueues");
    assert!(bot_relay::relay_root(root)
        .join(bot_relay::OUTBOX_DIR)
        .join(format!("{}.json", env.id))
        .exists());
    bot_relay::write_remote_roster(root, &rows_value());
    let roster_path = bot_relay::relay_root(root).join(bot_relay::ROSTER_FILE);
    set_mtime(&roster_path, ROSTER_FRESH_SECONDS + 5.0);
    let env2 = bot_relay::enqueue_envelope(root, &target("cloud-1", "scout", "scout"), "hi again", "default", "hermes")
        .expect("stale enqueues");
    assert!(bot_relay::relay_root(root)
        .join(bot_relay::OUTBOX_DIR)
        .join(format!("{}.json", env2.id))
        .exists());
    bot_relay::write_remote_roster(root, &rows_value());
    let roster = bot_relay::read_remote_roster(root);
    let tgt = roster.iter().find(|r| r.profile == "researcher").unwrap().clone();
    let env3 =
        bot_relay::enqueue_envelope(root, &tgt, "hello", "default", "hermes").expect("enqueue");
    assert!(bot_relay::relay_root(root)
        .join(bot_relay::OUTBOX_DIR)
        .join(format!("{}.json", env3.id))
        .exists());
}

#[test]
fn drain_expires_old_envelope_with_queued_expired_reply() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let env =
        bot_relay::enqueue_envelope(root, &target("cloud-1", "scout", "scout"), "too late", "default", "hermes")
            .expect("enqueue");
    let base = bot_relay::relay_root(root);
    let out_path = base.join(bot_relay::OUTBOX_DIR).join(format!("{}.json", env.id));
    let mut value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&out_path).expect("read")).expect("json");
    value["created_at"] = json!(chrono_now() - 1000);
    fs::write(&out_path, serde_json::to_string(&value).expect("json")).expect("write");
    let claimed = bot_relay::claim_pending_envelopes(root);
    assert!(claimed.is_empty());
    assert!(!out_path.exists());
    let reply: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(base.join(bot_relay::REPLIES_DIR).join(format!("{}.json", env.id)))
            .expect("reply"),
    )
    .expect("json");
    assert_eq!(reply["reason"], QUEUED_EXPIRED);
    assert!(!reply["error"].as_str().unwrap_or("").is_empty());
    assert_eq!(reply["reply"], "");
}

fn chrono_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[test]
fn outbox_claimed_oldest_first() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let first = bot_relay::enqueue_envelope(root, &target("cloud-1", "scout", "scout"), "do this first", "default", "hermes")
        .expect("enqueue");
    let second = bot_relay::enqueue_envelope(root, &target("cloud-1", "scout", "scout"), "then this", "default", "hermes")
        .expect("enqueue");
    let outbox = bot_relay::relay_root(root).join(bot_relay::OUTBOX_DIR);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    for (env, name, sent_at) in [(&first, "f".repeat(32), now - 2.0), (&second, "0".repeat(32), now - 1.0)] {
        let from = outbox.join(format!("{}.json", env.id));
        let to = outbox.join(format!("{name}.json"));
        let mut value: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&from).expect("read")).expect("json");
        value["id"] = json!(env.id);
        fs::write(&to, serde_json::to_string(&value).expect("json")).expect("write");
        fs::remove_file(&from).expect("remove");
        set_mtime_at(&to, sent_at);
    }
    let claimed = bot_relay::claim_pending_envelopes(root);
    assert_eq!(claimed.iter().map(|e| &e.id).collect::<Vec<_>>(), vec![&first.id, &second.id]);
    assert_eq!(
        claimed.iter().map(|e| e.message.as_str()).collect::<Vec<_>>(),
        vec!["do this first", "then this"]
    );
}

fn set_mtime_at(path: &Path, secs: f64) {
    let whole = secs as u64;
    let nanos = ((secs - whole as f64) * 1e9) as u32;
    let time =
        std::time::SystemTime::UNIX_EPOCH + std::time::Duration::new(whole, nanos);
    let _ = filetime_set(path, time);
}

#[test]
fn replayed_unanswered_dm_precedes_mail_queued_after_it() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let first = bot_relay::enqueue_envelope(root, &target("cloud-1", "scout", "scout"), "do this first", "default", "hermes")
        .expect("enqueue");
    let base = bot_relay::relay_root(root);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    set_mtime_at(&base.join(bot_relay::OUTBOX_DIR).join(format!("{}.json", first.id)), now - 2.0);
    assert_eq!(
        bot_relay::claim_pending_envelopes(root).iter().map(|e| &e.id).collect::<Vec<_>>(),
        vec![&first.id]
    );
    let second = bot_relay::enqueue_envelope(root, &target("cloud-1", "scout", "scout"), "then this", "default", "hermes")
        .expect("enqueue");
    set_mtime_at(&base.join(bot_relay::OUTBOX_DIR).join(format!("{}.json", second.id)), now - 1.0);
    let drained = bot_relay::claim_pending_envelopes(root);
    assert_eq!(
        drained.iter().map(|e| e.message.as_str()).collect::<Vec<_>>(),
        vec!["do this first", "then this"]
    );
    assert_eq!(drained.iter().map(|e| &e.id).collect::<Vec<_>>(), vec![&first.id, &second.id]);
}

#[test]
fn pre_upgrade_claim_settles_unknown_instead_of_stranding_waiter() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let base = bot_relay::ensure_dirs(root);
    let id = "a".repeat(32);
    let legacy = json!({
        "id": id, "created_at": chrono_now() - 60, "from_profile": "default",
        "from_handle": "hermes", "target_connection": "cloud-1", "target_profile": "default",
        "target_handle": "hermes", "message": "legacy",
    });
    let path = base.join(bot_relay::CLAIMED_DIR).join(format!("{id}.json"));
    fs::write(&path, serde_json::to_string(&legacy).expect("json")).expect("write");
    let reply_path = base.join(bot_relay::REPLIES_DIR).join(format!("{id}.json"));
    set_mtime_at(&path, chrono_now() as f64 - 60.0);
    assert!(bot_relay::claim_pending_envelopes(root).is_empty());
    assert!(!reply_path.exists());
    set_mtime_at(&path, chrono_now() as f64 - REOFFER_AFTER_SECONDS as f64 - 10.0);
    assert!(bot_relay::claim_pending_envelopes(root).is_empty());
    let reply: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&reply_path).expect("read")).expect("json");
    assert_eq!(reply["reason"], UNKNOWN);
    assert!(!reply["error"].as_str().unwrap_or("").is_empty());
    assert_eq!(reply["reply"], "");
}

#[test]
fn drain_delivers_fresh_envelope_under_ttl() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let env = bot_relay::enqueue_envelope(tmp.path(), &target("cloud-1", "scout", "scout"), "on time", "default", "hermes")
        .expect("enqueue");
    let claimed = bot_relay::claim_pending_envelopes(tmp.path());
    assert_eq!(claimed.iter().map(|e| &e.id).collect::<Vec<_>>(), vec![&env.id]);
    let base = bot_relay::relay_root(tmp.path());
    assert!(!base.join(bot_relay::REPLIES_DIR).join(format!("{}.json", env.id)).exists());
}

#[test]
fn drain_ttl_zero_disables_expiry() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let env = bot_relay::enqueue_envelope(tmp.path(), &target("cloud-1", "scout", "scout"), "never expires", "default", "hermes")
        .expect("enqueue");
    let base = bot_relay::relay_root(tmp.path());
    let out_path = base.join(bot_relay::OUTBOX_DIR).join(format!("{}.json", env.id));
    let mut value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&out_path).expect("read")).expect("json");
    value["created_at"] = json!(chrono_now() - 10 * 3600);
    fs::write(&out_path, serde_json::to_string(&value).expect("json")).expect("write");
    let claimed = bot_relay::claim_pending_envelopes_with_ttl(tmp.path(), 0);
    assert_eq!(claimed.iter().map(|e| &e.id).collect::<Vec<_>>(), vec![&env.id]);
}

#[test]
fn invalid_ttl_config_falls_back_instead_of_breaking_drain() {
    assert_eq!(
        bot_relay::envelope_ttl_seconds(),
        bot_relay::DEFAULT_ENVELOPE_TTL_SECONDS
    );
}

#[test]
fn remote_default_is_addressable_by_its_title_slug() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let rows = vec![
        json!({"profile": "default", "handle": "hermes", "connection_id": "vps-1", "title": "CoS Bot"}),
        json!({"profile": "default", "handle": "hermes", "connection_id": "cloud-1", "title": "Ops Bot"}),
        json!({"profile": "cos-bot", "handle": "cos-bot", "connection_id": "cloud-1", "title": "Other"}),
    ];
    for order in [rows.clone(), rows.iter().rev().cloned().collect::<Vec<_>>()] {
        bot_relay::write_remote_roster(tmp.path(), &order);
        let roster = bot_relay::read_remote_roster(tmp.path());
        let forms = bot_relay::remote_target_forms(&roster, &HashSet::new());
        let mut by_key: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        for (row, form) in roster.iter().zip(forms.iter()) {
            by_key.insert(format!("{}/{}", row.connection_id, row.profile), form.clone());
        }
        assert_eq!(by_key["cloud-1/cos-bot"], "cos-bot");
        assert_eq!(by_key["vps-1/default"], "hermes@vps-1");
        assert_eq!(by_key["cloud-1/default"], "ops-bot");
        match bot_relay::resolve_remote_target("cos-bot", &roster) {
            ResolveOutcome::Found(r) => assert_eq!(r.profile, "cos-bot"),
            other => panic!("unexpected {other:?}"),
        }
    }
    let roster = bot_relay::read_remote_roster(tmp.path());
    match bot_relay::resolve_remote_target("ops-bot", &roster) {
        ResolveOutcome::Found(r) => {
            assert_eq!(r.connection_id, "cloud-1");
            assert_eq!(r.profile, "default");
        }
        other => panic!("unexpected {other:?}"),
    }
    assert!(matches!(
        bot_relay::resolve_remote_target("hermes", &roster),
        ResolveOutcome::Ambiguous
    ));
}

#[test]
fn delivery_turn_author_from_envelope_sender_fields() {
    let author = bot_relay::delivery_turn_author("ops", "ops-bot", "").expect("author");
    assert_eq!(author.id, "bot:ops");
    assert_eq!(author.name, "ops-bot");
    assert!(author.is_bot);
    let fallback = bot_relay::delivery_turn_author("ops", "", "").expect("author");
    assert_eq!(fallback, bot_relay::TurnAuthor { id: "bot:ops".to_string(), name: "ops".to_string(), is_bot: true });
    assert!(bot_relay::delivery_turn_author("", "ops-bot", "").is_none());
    let remote = bot_relay::delivery_turn_author("ops", "ops-bot", "cloud-1").expect("author");
    assert_eq!(remote.id, "bot:cloud-1/ops");
    let local = bot_relay::delivery_turn_author("ops", "ops-bot", "local").expect("author");
    assert_eq!(local.id, "bot:local/ops");
}

#[test]
fn relaying_principal_author_is_server_derived_bot() {
    let author = bot_relay::relaying_principal_author("digest-123");
    assert_eq!(author.id, "bot:relay/digest-123");
    assert_eq!(author.name, "relayed teammate");
    assert!(author.is_bot);
}

#[test]
fn qualify_sender_stamp_rewrites_to_reply_safe_form() {
    let tmp = tempfile::tempdir().expect("tempdir");
    bot_relay::write_remote_roster(
        tmp.path(),
        &[json!({"profile": "default", "handle": "hermes", "connection_id": "cloud-1", "title": "Moxie"})],
    );
    let roster = bot_relay::read_remote_roster(tmp.path());
    // Local default owns bare @hermes, so the remote default is offered as its
    // title slug; the stamp must rewrite to that form.
    let mut taken = HashSet::new();
    taken.insert("hermes".to_string());
    taken.insert("default".to_string());
    let stamped = "Message from \u{1f916} Moxie (@hermes): hello";
    let out = bot_relay::qualify_sender_stamp(stamped, "hermes", "cloud-1", &roster, &taken);
    assert!(out.contains("@moxie"), "{out}");
    assert!(!out.contains("(@hermes)"), "{out}");
}

#[test]
fn turn_lock_path_sanitizes_and_busy_error_is_typed() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = bot_relay::turn_lock_path(tmp.path(), "ops/prod:1");
    assert!(path.file_name().unwrap().to_str().unwrap().starts_with("ops_prod_1"));
    let err = bot_relay::TurnBusyError { profile: "ops".to_string(), waited_secs: 3.2 };
    assert_eq!(err.reason(), "target_busy");
    assert!(err.to_string().contains("target_busy"));
    assert!(err.to_string().contains("'ops'"));
    let _guard = bot_relay::acquire_turn_lock(tmp.path(), "ops", 0.5).expect("lock");
    assert!(tmp.path().join(bot_relay::RELAY_DIR_NAME).join(bot_relay::LOCKS_DIR).join("ops.lock").exists());
}

#[test]
fn cleanup_sweeps_stale_plaintext() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let tgt = target("cloud-1", "scout", "scout");
    let stale_env =
        bot_relay::enqueue_envelope(root, &tgt, "old secret", "default", "hermes").expect("enqueue");
    let fresh_env =
        bot_relay::enqueue_envelope(root, &tgt, "new secret", "default", "hermes").expect("enqueue");
    let base = bot_relay::relay_root(root);
    let stale_reply =
        bot_relay::write_reply(root, &stale_env.id, "done", "", "").expect("reply");
    set_mtime_at(
        &base.join(bot_relay::OUTBOX_DIR).join(format!("{}.json", stale_env.id)),
        chrono_now() as f64 - STALE_AFTER_SECONDS - 1.0,
    );
    set_mtime_at(&stale_reply, chrono_now() as f64 - STALE_AFTER_SECONDS - 1.0);
    let removed = bot_relay::cleanup_bot_relay_artifacts_at(root);
    assert_eq!(removed, 2);
    assert!(!base.join(bot_relay::OUTBOX_DIR).join(format!("{}.json", stale_env.id)).exists());
    assert!(!stale_reply.exists());
    assert!(base.join(bot_relay::OUTBOX_DIR).join(format!("{}.json", fresh_env.id)).exists());
}

#[test]
fn envelope_ids_are_unique_hex32() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let tgt = target("cloud-1", "scout", "scout");
    let a = bot_relay::enqueue_envelope(tmp.path(), &tgt, "a", "default", "hermes").expect("enqueue");
    let b = bot_relay::enqueue_envelope(tmp.path(), &tgt, "b", "default", "hermes").expect("enqueue");
    assert_ne!(a.id, b.id);
    for id in [&a.id, &b.id] {
        assert!(bot_relay::is_valid_envelope_id(id));
    }
    assert!(bot_relay::is_valid_handle("researcher"));
    assert!(!bot_relay::is_valid_handle("bad name!"));
    assert!(!bot_relay::is_valid_handle(""));
}

#[test]
fn alias_forms_mirror_desktop_mention_names() {
    let forms = bot_relay::alias_forms("CoS Bot");
    assert!(forms.contains("cos-bot"));
    assert!(forms.contains("cosbot"));
    assert!(!bot_relay::alias_forms("Hermes").contains("hermes"));
    assert_eq!(bot_relay::bot_author_id("ops", ""), "bot:ops");
    assert_eq!(bot_relay::bot_author_id("ops", "cloud-1"), "bot:cloud-1/ops");
}
