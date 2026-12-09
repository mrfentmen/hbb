//! Parity tests for `cron/scheduler_delivery_unloaded.py` @ a6d60ed.
//!
//! Upstream: `tests/cron/test_cron_unloaded_plugin_home.py` (reported remedy),
//! `tests/gateway/test_webhook_profile_egress.py` (moved-platform hints).
//! Executable check deferred to CI (RULES §0.1).

use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use hermes_cron::scheduler_delivery_unloaded::{
    moved_platform_hint, moved_platform_ref, note_unloaded_homes, saved_home_channel,
    unloaded_home_error, unloaded_home_platforms, RefTarget,
};
use serde_json::json;

const YUANBAO_HINT: &str = ". Yuanbao moved out of core into the 'yuanbao' plugin: install it with `hermes plugins install yuanbao`";
const DINGTALK_HINT: &str = ". DingTalk moved out of core into the 'dingtalk' plugin: install it with `hermes plugins install dingtalk`";

fn hint(platform: &str) -> String {
    if platform == "yuanbao" {
        YUANBAO_HINT.to_owned()
    } else {
        String::new()
    }
}

#[test]
fn saved_home_channel_requires_a_truthy_chat_id() {
    let block = json!({"home_channel": {"platform": "yuanbao", "chat_id": "group:555"}});
    let home = saved_home_channel(Some(&block));
    assert_eq!(home.get("chat_id"), Some(&json!("group:555")));

    let missing = json!({"home_channel": {"platform": "yuanbao"}});
    assert!(saved_home_channel(Some(&missing)).is_empty());
    let blank = json!({"home_channel": {"chat_id": ""}});
    assert!(saved_home_channel(Some(&blank)).is_empty());
    let scalar = json!({"home_channel": "group:555"});
    assert!(saved_home_channel(Some(&scalar)).is_empty());
    assert!(saved_home_channel(None).is_empty());
}

#[test]
fn unloaded_home_platforms_are_sorted_and_core_and_loaded_are_excluded() {
    let blocks = json!({
        "zeta": {"home_channel": {"chat_id": "1"}},
        "alpha": {"home_channel": {"chat_id": "2"}},
        "telegram": {"home_channel": {"chat_id": "3"}},
        "local": {"home_channel": {"chat_id": "4"}},
        "relay": {"home_channel": {"chat_id": "5"}},
        "msgraph_webhook": {"home_channel": {"chat_id": "6"}},
        "sms": {"home_channel": {"chat_id": "7"}},
        "no_chat": {"home_channel": {"platform": "x"}},
        "loaded": {"home_channel": {"chat_id": "8"}},
    });
    let map = blocks.as_object().unwrap();
    let known: HashSet<String> = ["telegram"].into_iter().map(str::to_owned).collect();
    let non_push: HashSet<String> = ["sms"].into_iter().map(str::to_owned).collect();
    let registered = |name: &str| name == "loaded" || name == "telegram";

    let names = unloaded_home_platforms(map, &known, &non_push, &registered);
    assert_eq!(names, vec!["alpha".to_owned(), "zeta".to_owned()]);
}

#[test]
fn unloaded_home_error_names_the_install_or_the_generic_remedy() {
    assert_eq!(
        unloaded_home_error("yuanbao", &hint),
        "yuanbao home channel skipped: no loaded plugin provides the platform. Yuanbao moved out of core into the 'yuanbao' plugin: install it with `hermes plugins install yuanbao`, or remove platforms.yuanbao.home_channel from config.yaml"
    );
    assert_eq!(
        unloaded_home_error("mystery", &hint),
        "mystery home channel skipped: no loaded plugin provides the platform. Install or enable the plugin that provides 'mystery' (`hermes plugins list`), or remove platforms.mystery.home_channel from config.yaml"
    );
}

#[test]
fn note_unloaded_homes_appends_each_distinct_error_once() {
    let mut skipped = vec!["existing".to_owned()];
    note_unloaded_homes(["yuanbao", "yuanbao", "mystery"], Some(&mut skipped), &hint);
    assert_eq!(skipped.len(), 3);
    assert_eq!(skipped[0], "existing");
    assert!(skipped[1].contains("yuanbao home channel skipped"));
    assert!(skipped[1].contains("hermes plugins install yuanbao"));
    assert!(skipped[2].contains("`hermes plugins list`"));

    note_unloaded_homes(["yuanbao"], None, &hint);
}

#[test]
fn moved_platform_hint_is_normalized_and_registry_gated() {
    let calls: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let recording_hint = |name: &str| {
        calls.borrow_mut().push(name.to_owned());
        if name == "dingtalk" {
            DINGTALK_HINT.to_owned()
        } else {
            String::new()
        }
    };

    let missing = moved_platform_hint("  DingTalk ", &|_| false, &recording_hint);
    assert_eq!(
        missing,
        ". DingTalk moved out of core into the 'dingtalk' plugin: install it with `hermes plugins install dingtalk`"
    );
    assert_eq!(calls.borrow().as_slice(), &["dingtalk".to_owned()]);

    let loaded = moved_platform_hint("DingTalk", &|name| name == "dingtalk", &recording_hint);
    assert_eq!(loaded, "");
    assert_eq!(calls.borrow().len(), 1);
}

#[test]
fn moved_platform_ref_prefers_the_primary_parser() {
    let validated = Cell::new(0);
    let primary = |_key: &str, _reference: &str| {
        Some(RefTarget {
            chat_id: Some("parsed".to_owned()),
            thread_id: Some("topic".to_owned()),
            error: None,
        })
    };
    let validate = |_key: &str, _reference: &str, chat: &str, _thread: Option<&str>| {
        validated.set(validated.get() + 1);
        RefTarget {
            chat_id: Some(chat.to_owned()),
            thread_id: None,
            error: None,
        }
    };

    let target = moved_platform_ref("yuanbao", "chat:thread", &primary, &validate);
    assert_eq!(target.chat_id.as_deref(), Some("parsed"));
    assert_eq!(target.thread_id.as_deref(), Some("topic"));
    assert_eq!(validated.get(), 0);
}

#[test]
fn moved_platform_ref_splits_generic_ref_then_validates() {
    let seen: RefCell<Vec<(String, Option<String>)>> = RefCell::new(Vec::new());
    let validate = |_key: &str, _reference: &str, chat: &str, thread: Option<&str>| {
        seen.borrow_mut()
            .push((chat.to_owned(), thread.map(str::to_owned)));
        RefTarget {
            chat_id: Some(chat.to_owned()),
            thread_id: thread.map(str::to_owned),
            error: None,
        }
    };
    let unclaimed = |_key: &str, _reference: &str| None;

    let nested = moved_platform_ref("yuanbao", "chat:thread:extra", &unclaimed, &validate);
    assert_eq!(nested.chat_id.as_deref(), Some("chat"));
    assert_eq!(nested.thread_id.as_deref(), Some("thread:extra"));

    let bare = moved_platform_ref("yuanbao", "chat", &unclaimed, &validate);
    assert_eq!(bare.thread_id, None);

    let trailing = moved_platform_ref("yuanbao", "chat:", &unclaimed, &validate);
    assert_eq!(trailing.thread_id, None);
    assert_eq!(seen.borrow().len(), 3);
}

#[test]
fn moved_platform_ref_propagates_parser_and_validator_errors() {
    let parser_error = RefTarget {
        chat_id: None,
        thread_id: None,
        error: Some("Target parser failed for platform 'yuanbao'".to_owned()),
    };
    let parser = |_key: &str, _reference: &str| Some(parser_error.clone());
    let unreachable = |_key: &str, _reference: &str, _chat: &str, _thread: Option<&str>| {
        panic!("validator must not run after a parser claim")
    };
    assert_eq!(
        moved_platform_ref("yuanbao", "chat:thread", &parser, &unreachable),
        parser_error
    );

    let validator_error = RefTarget {
        chat_id: None,
        thread_id: None,
        error: Some("Invalid target 'chat:thread' on yuanbao".to_owned()),
    };
    let unclaimed = |_key: &str, _reference: &str| None;
    let reject =
        |_key: &str, _reference: &str, _chat: &str, _thread: Option<&str>| validator_error.clone();
    assert_eq!(
        moved_platform_ref("yuanbao", "chat:thread", &unclaimed, &reject),
        validator_error
    );
}
