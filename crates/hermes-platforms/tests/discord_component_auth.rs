//! Parity tests for the pinned `plugins/platforms/discord/adapter_component_auth.py` port.
//! Mirrors `tests/gateway/test_discord_component_auth.py`: explicit allow-all, snapshot users
//! confirmed by the live check, role OR semantics, fail-closed role data, pairing fallback,
//! chat labelling and opener refusal. The three upstream env vars and the pairing store are
//! supplied by local doubles; no production dependency is mocked.

use hermes_platforms::platforms::discord::adapter_component_auth::{
    check_auth, component_chat_context, opener_refusal, ChatContext, ComponentInteraction,
    ComponentUser, ComponentView, Guild, RefusalResolvers,
};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};

fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |key| {
        pairs
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| (*v).to_string())
    }
}

fn no_env(_key: &str) -> Option<String> {
    None
}

fn no_pair(_platform: &str, _uid: &str) -> bool {
    false
}

fn clicker(id: &str) -> ComponentInteraction {
    ComponentInteraction {
        user: Some(ComponentUser {
            id: Some(id.to_string()),
            role_ids: None,
        }),
        channel_id: None,
        guild: None,
        channel_is_thread: false,
    }
}

#[test]
fn explicit_allow_all_passes() {
    for (key, value) in [
        ("DISCORD_ALLOW_ALL_USERS", "true"),
        ("GATEWAY_ALLOW_ALL_USERS", "yes"),
    ] {
        assert!(check_auth(
            &clicker("11111"),
            &[],
            &[],
            &env(&[(key, value)]),
            None,
            &no_pair
        ));
    }
}

#[test]
fn allow_all_trims_lowercases_and_only_truthy_values_pass() {
    assert!(check_auth(
        &clicker("1"),
        &[],
        &[],
        &env(&[("DISCORD_ALLOW_ALL_USERS", " YES ")]),
        None,
        &no_pair
    ));
    assert!(!check_auth(
        &clicker("1"),
        &[],
        &[],
        &env(&[("DISCORD_ALLOW_ALL_USERS", "false")]),
        None,
        &no_pair
    ));
}

#[test]
fn allow_all_still_requires_a_clicker_id() {
    let no_user = ComponentInteraction {
        user: None,
        ..clicker("11111")
    };
    let no_id = ComponentInteraction {
        user: Some(ComponentUser {
            id: None,
            role_ids: None,
        }),
        ..clicker("11111")
    };
    let pairs = [("DISCORD_ALLOW_ALL_USERS", "true")];
    let e = env(&pairs);
    assert!(!check_auth(&no_user, &[], &[], &e, None, &no_pair));
    assert!(!check_auth(&no_id, &[], &[], &e, None, &no_pair));
}

#[test]
fn snapshot_user_is_confirmed_with_the_live_check() {
    for snapshot in [&["11111"][..], &["*"][..]] {
        let allowed: Vec<String> = snapshot.iter().map(|s| s.to_string()).collect();
        for (verdict, expected) in [(None, true), (Some(true), true), (Some(false), false)] {
            let seen = RefCell::new(None::<String>);
            let live = |i: &ComponentInteraction| -> Option<bool> {
                *seen.borrow_mut() = i.user.as_ref().and_then(|u| u.id.clone());
                verdict
            };
            assert_eq!(
                check_auth(
                    &clicker("11111"),
                    &allowed,
                    &[],
                    &no_env,
                    Some(&live),
                    &no_pair
                ),
                expected
            );
            assert_eq!(seen.borrow().as_deref(), Some("11111"));
        }
    }
}

#[test]
fn live_check_runs_only_for_a_snapshot_admission() {
    let calls = Cell::new(0);
    let live = |_i: &ComponentInteraction| -> Option<bool> {
        calls.set(calls.get() + 1);
        Some(true)
    };
    assert!(!check_auth(
        &clicker("999"),
        &["11111".to_string()],
        &[],
        &no_env,
        Some(&live),
        &no_pair
    ));
    assert_eq!(calls.get(), 0);
}

#[test]
fn global_allowed_users_are_comma_split_and_trimmed() {
    let pairs = [("GATEWAY_ALLOWED_USERS", " 100 , 200 ,, ")];
    let e = env(&pairs);
    assert!(check_auth(&clicker("200"), &[], &[], &e, None, &no_pair));
    assert!(!check_auth(&clicker("999"), &[], &[], &e, None, &no_pair));
}

#[test]
fn role_allowlist_grants_by_intersection() {
    let mut admitted = clicker("99999");
    admitted.user.as_mut().unwrap().role_ids = Some(vec!["42".to_string()]);
    assert!(check_auth(
        &admitted,
        &[],
        &["42".to_string()],
        &no_env,
        None,
        &no_pair
    ));

    let mut rejected = clicker("99999");
    rejected.user.as_mut().unwrap().role_ids = Some(vec!["7".to_string()]);
    assert!(!check_auth(
        &rejected,
        &[],
        &["42".to_string()],
        &no_env,
        None,
        &no_pair
    ));
}

#[test]
fn missing_role_data_fails_closed_before_pairing() {
    let calls = Cell::new(0);
    let approved = |_p: &str, _u: &str| -> bool {
        calls.set(calls.get() + 1);
        true
    };
    assert!(!check_auth(
        &clicker("11111"),
        &[],
        &["42".to_string()],
        &no_env,
        None,
        &approved
    ));
    assert_eq!(calls.get(), 0);
}

#[test]
fn denied_user_falls_through_to_pairing() {
    let seen = RefCell::new(Vec::new());
    let approved = |p: &str, u: &str| -> bool {
        seen.borrow_mut().push((p.to_string(), u.to_string()));
        true
    };
    assert!(check_auth(
        &clicker("11111"),
        &["999".to_string()],
        &[],
        &no_env,
        None,
        &approved
    ));
    assert_eq!(
        seen.into_inner(),
        vec![("discord".to_string(), "11111".to_string())]
    );
}

#[test]
fn empty_allowlists_reject_by_default() {
    assert!(!check_auth(
        &clicker("99999"),
        &[],
        &[],
        &no_env,
        None,
        &no_pair
    ));
}

#[test]
fn pairing_approved_user_passes_with_no_allowlists() {
    let approved = |p: &str, u: &str| p == "discord" && u == "11111";
    assert!(check_auth(
        &clicker("11111"),
        &[],
        &[],
        &no_env,
        None,
        &approved
    ));
}

#[test]
fn chat_context_labels_dm_thread_group() {
    let mut i = clicker("555");
    i.channel_id = Some("555".to_string());
    assert_eq!(
        component_chat_context(&i),
        ChatContext {
            chat_type: "dm",
            chat_id: Some("555".to_string()),
            thread_id: None,
        }
    );
    i.guild = Some(Guild);
    assert_eq!(
        component_chat_context(&i),
        ChatContext {
            chat_type: "group",
            chat_id: Some("555".to_string()),
            thread_id: None,
        }
    );
    i.channel_is_thread = true;
    assert_eq!(
        component_chat_context(&i),
        ChatContext {
            chat_type: "thread",
            chat_id: Some("555".to_string()),
            thread_id: Some("555".to_string()),
        }
    );

    let mut no_channel = clicker("555");
    no_channel.guild = Some(Guild);
    no_channel.channel_is_thread = true;
    assert_eq!(
        component_chat_context(&no_channel),
        ChatContext {
            chat_type: "thread",
            chat_id: None,
            thread_id: None,
        }
    );
}

#[test]
fn opener_refusal_uses_the_model_picker_callback_first() {
    let view = ComponentView {
        answer_extra: json!({"scope": 1}),
        on_model_selected: Some(json!("model-cb")),
        on_choice_selected: Some(json!("choice-cb")),
        is_update_prompt: false,
    };
    let r = RefusalResolvers {
        picker: &|cb: &Value, actor: &str, extra: &Value| -> Option<String> {
            assert_eq!(cb, &json!("model-cb"));
            assert_eq!(actor, "11111");
            assert_eq!(extra, &json!({"scope": 1}));
            Some("Alice".to_string())
        },
        update_prompt: &|_a: &str, _e: &Value| -> Option<String> {
            panic!("update resolver must not run for a picker")
        },
        text: &|name: &str| -> String { format!("only {name} can answer") },
    };
    assert_eq!(
        opener_refusal(&view, &clicker("11111"), &r).as_deref(),
        Some("only Alice can answer")
    );
}

#[test]
fn opener_refusal_uses_choice_callback_or_update_prompt() {
    let choice = ComponentView {
        answer_extra: Value::Null,
        on_model_selected: None,
        on_choice_selected: Some(json!("choice-cb")),
        is_update_prompt: false,
    };
    let r = RefusalResolvers {
        picker: &|cb: &Value, actor: &str, extra: &Value| -> Option<String> {
            assert_eq!(cb, &json!("choice-cb"));
            assert_eq!(actor, "11111");
            assert_eq!(extra, &json!({}));
            Some("Bob".to_string())
        },
        update_prompt: &|_a: &str, _e: &Value| -> Option<String> { None },
        text: &|name: &str| -> String { format!("only {name} can answer") },
    };
    assert_eq!(
        opener_refusal(&choice, &clicker("11111"), &r).as_deref(),
        Some("only Bob can answer")
    );

    let update = ComponentView {
        answer_extra: json!({}),
        on_model_selected: None,
        on_choice_selected: None,
        is_update_prompt: true,
    };
    let calls = Cell::new(0);
    let r = RefusalResolvers {
        picker: &|_cb: &Value, _a: &str, _e: &Value| -> Option<String> {
            panic!("picker must not run for the update prompt")
        },
        update_prompt: &|actor: &str, extra: &Value| -> Option<String> {
            assert_eq!(actor, "11111");
            assert_eq!(extra, &json!({}));
            calls.set(calls.get() + 1);
            Some("Carol".to_string())
        },
        text: &|name: &str| -> String { format!("only {name} can answer") },
    };
    assert_eq!(
        opener_refusal(&update, &clicker("11111"), &r).as_deref(),
        Some("only Carol can answer")
    );
    assert_eq!(calls.get(), 1);
}

#[test]
fn opener_refusal_ignores_other_views_and_empty_requesters() {
    let other = ComponentView {
        answer_extra: json!({}),
        on_model_selected: None,
        on_choice_selected: None,
        is_update_prompt: false,
    };
    let picker = ComponentView {
        on_model_selected: Some(json!("cb")),
        ..other.clone()
    };
    let r = RefusalResolvers {
        picker: &|_cb: &Value, _a: &str, _e: &Value| -> Option<String> { Some(String::new()) },
        update_prompt: &|_a: &str, _e: &Value| -> Option<String> { None },
        text: &|_name: &str| -> String { panic!("empty requester must not be localized") },
    };
    assert_eq!(opener_refusal(&other, &clicker("11111"), &r), None);
    assert_eq!(opener_refusal(&picker, &clicker("11111"), &r), None);

    let no_user = ComponentInteraction {
        user: None,
        ..clicker("11111")
    };
    assert_eq!(opener_refusal(&picker, &no_user, &r), None);
}
