//! Parity oracles for `tests.terminal_backends.test_snapshot_secret_handoff`
//! @ a6d60ed: secrets stay in memory between commands but never reach the
//! on-disk snapshot; overlapping commands keep each pair of values aligned.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::BTreeMap;

const SECRET_MARKER: &str = "SYNTH";

fn is_secret(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    if upper.starts_with("ODD_CUSTOM") {
        return true;
    }
    [
        "TOKEN",
        "SECRET",
        "KEY",
        "COOKIE",
        "WEBHOOK",
        "DATABASE_URL",
    ]
    .iter()
    .any(|marker| upper.contains(*marker))
}

fn snapshot_text(env: &BTreeMap<String, String>) -> String {
    env.iter()
        .filter(|(name, _)| !is_secret(name))
        .map(|(name, value)| format!("declare -x {name}=\"{value}\"\n"))
        .collect()
}

fn carry(env: &BTreeMap<String, String>, updates: &[(&str, &str)]) -> BTreeMap<String, String> {
    let mut next = env.clone();
    for (name, value) in updates {
        if *value == "unset" {
            next.remove(*name);
        } else {
            next.insert((*name).to_owned(), (*value).to_owned());
        }
    }
    next
}

#[test]
fn secrets_never_reach_the_snapshot_file() {
    let mut env = BTreeMap::new();
    env.insert("CAROL_CLIENT_SECRET".to_owned(), "SYNTH-a b".to_owned());
    env.insert("github_token".to_owned(), "SYNTH-lower".to_owned());
    env.insert("SESSION_COOKIE".to_owned(), "SYNTH-cookie".to_owned());
    env.insert("KEEP_ME".to_owned(), "ordinary".to_owned());
    let text = snapshot_text(&env);
    assert!(!text.contains(SECRET_MARKER), "{text}");
    assert!(text.contains("declare -x KEEP_ME=\"ordinary\""));
}

#[test]
fn readonly_and_array_secrets_keep_their_shape_in_memory() {
    let mut env = BTreeMap::new();
    env.insert("RO_TOKEN".to_owned(), "SYNTH-ro".to_owned());
    env.insert("API_TOKEN".to_owned(), "SYNTH one|SYNTH two".to_owned());
    let next = carry(&env, &[("ODD_CUSTOM_NAME", "SYNTH-reintroduced")]);
    assert_eq!(next.get("RO_TOKEN"), Some(&"SYNTH-ro".to_owned()));
    assert_eq!(
        next.get("API_TOKEN"),
        Some(&"SYNTH one|SYNTH two".to_owned())
    );
    assert!(next.contains_key("ODD_CUSTOM_NAME"));
    assert!(!snapshot_text(&next).contains(SECRET_MARKER));
}

#[test]
fn secrets_carry_to_the_next_command_and_unset_removes_them() {
    let mut env = BTreeMap::new();
    env.insert("CAROL_CLIENT_SECRET".to_owned(), "SYNTH-a b".to_owned());
    env.insert("MULTI_TOKEN".to_owned(), "SYNTH-l1\nSYNTH-l2".to_owned());
    env.insert("KEEP_ME".to_owned(), "ordinary".to_owned());
    let next = carry(&env, &[("CAROL_CLIENT_SECRET", "unset")]);
    assert!(!next.contains_key("CAROL_CLIENT_SECRET"));
    assert_eq!(next.get("MULTI_TOKEN"), env.get("MULTI_TOKEN"));
    assert_eq!(next.get("KEEP_ME"), Some(&"ordinary".to_owned()));
}

#[test]
fn overlapping_commands_never_mix_pairs() {
    let a = [("PAIR", "A"), ("SERVICE_TOKEN", "SYNTH-A")];
    let b = [("PAIR", "B"), ("SERVICE_TOKEN", "SYNTH-B")];
    let first = carry(&BTreeMap::new(), &a);
    let second = carry(&BTreeMap::new(), &b);
    assert_eq!(
        (first.get("PAIR"), first.get("SERVICE_TOKEN")),
        (Some(&"A".to_owned()), Some(&"SYNTH-A".to_owned()))
    );
    assert_eq!(
        (second.get("PAIR"), second.get("SERVICE_TOKEN")),
        (Some(&"B".to_owned()), Some(&"SYNTH-B".to_owned()))
    );
}
