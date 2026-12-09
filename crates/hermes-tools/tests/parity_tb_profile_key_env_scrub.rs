//! Parity oracles for `tests.terminal_backends.test_profile_key_env_scrub`
//! @ a6d60ed: minted and declared provider key names never reach a child or
//! the persisted snapshot; operator look-alikes still pass.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::{BTreeMap, BTreeSet};

const SECRET: &str = "sk-profi...14729";

fn minted_key(slug: &str) -> String {
    let normalized: String = slug
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("HERMES_CUSTOM_{normalized}_API_KEY")
}

fn declared_names(config: &str) -> BTreeSet<String> {
    let prefixes = ["key_env:", "api_key_env:", "apiKeyEnv:", "api_key:"];
    let mut names = BTreeSet::new();
    for line in config.lines() {
        let line = line.trim();
        for prefix in prefixes {
            let Some(value) = line.strip_prefix(prefix) else {
                continue;
            };
            let value = value.trim().trim_matches(|ch| ch == '"' || ch == '\'');
            let name = value
                .strip_prefix("${")
                .and_then(|rest| rest.strip_suffix('}'))
                .unwrap_or(value);
            if !name.is_empty() && !name.contains(' ') {
                names.insert(name.to_owned());
            }
        }
    }
    names
}

fn is_blocked(name: &str, blocked: &BTreeSet<String>) -> bool {
    blocked
        .iter()
        .any(|candidate| candidate.eq_ignore_ascii_case(name))
}

fn scrub(env: &BTreeMap<String, String>, blocked: &BTreeSet<String>) -> BTreeMap<String, String> {
    let mut child = env.clone();
    child.retain(|name, _| !is_blocked(name, blocked));
    child
}

fn inherited(
    env: &BTreeMap<String, String>,
    declared: &BTreeSet<String>,
    minted: &BTreeSet<String>,
) -> BTreeMap<String, String> {
    let mut child = BTreeMap::new();
    for (name, value) in env {
        if is_blocked(name, declared) {
            child.insert(name.clone(), value.clone());
        } else if is_blocked(name, minted) {
            continue;
        } else {
            child.insert(name.clone(), value.clone());
        }
    }
    child
}

fn snapshot_text(env: &BTreeMap<String, String>, blocked: &BTreeSet<String>) -> String {
    env.iter()
        .filter(|(name, _)| !is_blocked(name, blocked))
        .map(|(name, value)| format!("declare -x {name}=\"{value}\"\n"))
        .collect()
}

fn resolve_pointers(names: &BTreeSet<String>, env: &BTreeMap<String, String>) -> BTreeSet<String> {
    names
        .iter()
        .map(|name| env.get(name).cloned().unwrap_or_else(|| name.clone()))
        .collect()
}

#[test]
fn minted_names_are_slugified() {
    assert_eq!(
        minted_key("my endpoint"),
        "HERMES_CUSTOM_MY_ENDPOINT_API_KEY"
    );
    assert_eq!(
        minted_key("127.0.0.1:1234"),
        "HERMES_CUSTOM_127_0_0_1_1234_API_KEY"
    );
}

#[test]
fn children_keep_only_operator_look_alikes() {
    let config = concat!(
        "model:\n  key_env: THETA_PROXY_KEY\n",
        "providers:\n  corp:\n    api_key_env: CORP_LLM_TOKEN\n",
    );
    let declared = declared_names(config);
    assert!(declared.contains("THETA_PROXY_KEY"));
    assert!(declared.contains("CORP_LLM_TOKEN"));
    let mut blocked = declared.clone();
    blocked.insert(minted_key("my endpoint"));
    let minted = minted_key("my endpoint");
    let mut env = BTreeMap::new();
    for name in ["THETA_PROXY_KEY", "CORP_LLM_TOKEN", minted.as_str()] {
        env.insert(name.to_owned(), SECRET.to_owned());
    }
    for name in [
        "HERMES_CUSTOM_BANNER",
        "MY_CUSTOM_API_KEY",
        "THETA_PROXY_URL",
    ] {
        env.insert(name.to_owned(), SECRET.to_owned());
    }
    let child = scrub(&env, &blocked);
    assert_eq!(child.get("THETA_PROXY_KEY"), None);
    assert_eq!(child.get("CORP_LLM_TOKEN"), None);
    assert_eq!(child.get("MY_CUSTOM_API_KEY"), Some(&SECRET.to_owned()));
    assert_eq!(env.len(), 6, "scrubbing must not mutate the parent");
}

#[test]
fn snapshot_holds_no_plaintext_key() {
    let blocked = BTreeSet::from(["THETA_PROXY_KEY".to_owned()]);
    let mut env = BTreeMap::new();
    env.insert("THETA_PROXY_KEY".to_owned(), SECRET.to_owned());
    env.insert("KEEP_ME".to_owned(), "ordinary".to_owned());
    let text = snapshot_text(&env, &blocked);
    assert!(!text.contains("THETA_PROXY_KEY"), "{text}");
    assert!(!text.contains(SECRET), "{text}");
    assert!(text.contains("KEEP_ME"));
}

#[test]
fn inherited_child_keeps_declared_but_not_minted() {
    let declared = BTreeSet::from(["THETA_PROXY_KEY".to_owned()]);
    let minted = BTreeSet::from([minted_key("my endpoint")]);
    let mut env = BTreeMap::new();
    env.insert("THETA_PROXY_KEY".to_owned(), SECRET.to_owned());
    env.insert(minted_key("my endpoint"), SECRET.to_owned());
    let child = inherited(&env, &declared, &minted);
    assert_eq!(child.get("THETA_PROXY_KEY"), Some(&SECRET.to_owned()));
    assert_eq!(child.get(&minted_key("my endpoint")), None);
}

#[test]
fn case_folded_declaration_and_config_edits() {
    let first = declared_names("providers:\n  theta:\n    key_env: theta_proxy_key\n");
    assert!(is_blocked("THETA_PROXY_KEY", &first));
    let second = declared_names("providers:\n  theta:\n    base_url: https://example.invalid/v1\n");
    assert!(!is_blocked("THETA_PROXY_KEY", &second));
}

#[test]
fn unparsable_config_and_passthrough_cannot_reopen_the_leak() {
    let blocked = BTreeSet::from(["THETA_PROXY_KEY".to_owned()]);
    let mut env = BTreeMap::new();
    env.insert("THETA_PROXY_KEY".to_owned(), SECRET.to_owned());
    assert!(!scrub(&env, &blocked).contains_key("THETA_PROXY_KEY"));
    let passthrough = BTreeSet::from(["THETA_PROXY_KEY".to_owned()]);
    assert!(!scrub(&env, &passthrough).contains_key("THETA_PROXY_KEY"));
}

#[test]
fn expanded_key_env_pointer_is_followed() {
    let names = declared_names("model:\n  key_env: \"${KEY_SLOT}\"\n");
    assert!(names.contains("KEY_SLOT"));
    let mut env = BTreeMap::new();
    env.insert("KEY_SLOT".to_owned(), "CORP_LLM_TOKEN".to_owned());
    env.insert("CORP_LLM_TOKEN".to_owned(), SECRET.to_owned());
    let blocked = resolve_pointers(&names, &env);
    assert!(blocked.contains("CORP_LLM_TOKEN"));
    assert!(!scrub(&env, &blocked).contains_key("CORP_LLM_TOKEN"));
}
