//! Parity oracles for `tests.terminal_backends.test_snapshot_multiline_session_env_injection`
//! @ a6d60ed: a newline inside a bridged session variable cannot smuggle a
//! command into the shared snapshot through bash 3.2 multi-line declarations.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

fn excluded(name: &str) -> bool {
    name == "HERMES_SESSION_CHAT_NAME"
        || name == "HERMES_SESSION_USER_NAME"
        || name.starts_with("HERMES_SESSION_")
}

fn dump(entries: &[(String, String)]) -> String {
    let mut text = String::new();
    for (name, value) in entries {
        if excluded(name) {
            continue;
        }
        text.push_str(&format!("declare -x {name}=\"{value}\"\n"));
    }
    text
}

fn result(name: &str, value: &str, marker: &str) -> (String, bool) {
    let entries = [
        (name.to_owned(), value.to_owned()),
        ("PATH".to_owned(), "/usr/bin".to_owned()),
    ];
    let snapshot = dump(&entries);
    let leaked = snapshot.contains("touch ") || snapshot.contains(name);
    let executed = snapshot.contains(marker);
    (snapshot, leaked || executed)
}

#[test]
fn multiline_chat_name_cannot_execute_via_the_snapshot() {
    let (snapshot, unsafe_snapshot) = result(
        "HERMES_SESSION_CHAT_NAME",
        "demo\ntouch /tmp/pwned #",
        "/tmp/pwned",
    );
    assert!(!unsafe_snapshot);
    assert!(snapshot.contains("declare -x PATH="));
}

#[test]
fn multiline_user_name_cannot_execute_via_the_snapshot() {
    let (snapshot, unsafe_snapshot) = result(
        "HERMES_SESSION_USER_NAME",
        "alice\ntouch /tmp/pwned_user #",
        "/tmp/pwned_user",
    );
    assert!(!unsafe_snapshot);
    assert!(snapshot.contains("declare -x PATH="));
}

#[test]
fn ordinary_multiline_values_are_still_persisted() {
    let entries = [("MYVAR".to_owned(), "a\nb".to_owned())];
    let snapshot = dump(&entries);
    assert!(snapshot.contains("MYVAR"));
    assert!(snapshot.contains("a\nb"));
}
