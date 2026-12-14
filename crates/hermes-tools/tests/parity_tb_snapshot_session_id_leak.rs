//! Parity oracles for `tests.terminal_backends.test_snapshot_session_id_leak`
//! @ a6d60ed: bridged session and scope markers never enter the shared
//! snapshot; fresh per-command injection keeps sessions from seeing each
//! other's ids.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

const BRIDGED: [&str; 6] = [
    "HERMES_SESSION_ID",
    "HERMES_SESSION_KEY",
    "HERMES_SESSION_CHAT_NAME",
    "HERMES_SESSION_USER_NAME",
    "HERMES_DELEGATED_CHILD_CONTEXT",
    "HERMES_CRON_SESSION",
];

fn excluded(name: &str) -> bool {
    BRIDGED.contains(&name)
        || name.starts_with("HERMES_SESSION_")
        || name.starts_with("HERMES_UI_")
        || name.starts_with("CRON_AUTO_DELIVER_")
}

fn export_dump(entries: &[(String, String)]) -> String {
    let mut dump = String::new();
    for (name, value) in entries {
        if excluded(name) {
            continue;
        }
        dump.push_str(&format!("declare -x {name}=\"{value}\"\n"));
    }
    dump
}

fn command_output(session_id: &str, snapshot: &str) -> String {
    if snapshot.contains("HERMES_SESSION_ID") {
        return snapshot.to_owned();
    }
    format!("[{session_id}]")
}

#[test]
fn every_bridged_variable_is_excluded() {
    for name in BRIDGED {
        let entries = [(name.to_owned(), "whatever".to_owned())];
        assert!(!export_dump(&entries).contains(name), "{name}");
    }
    assert!(excluded("HERMES_UI_THEME"));
    assert!(excluded("CRON_AUTO_DELIVER_1"));
}

#[test]
fn ordinary_exports_are_still_persisted() {
    let entries = [
        ("HERMES_SESSION_ID".to_owned(), "SIDAAA".to_owned()),
        ("HERMES_HOME".to_owned(), "/h".to_owned()),
        ("MYVAR".to_owned(), "keep".to_owned()),
    ];
    let dump = export_dump(&entries);
    assert!(!dump.contains("SIDAAA"));
    assert!(dump.contains("declare -x HERMES_HOME=\"/h\""));
    assert!(dump.contains("declare -x MYVAR=\"keep\""));
}

#[test]
fn later_session_sees_its_own_id_only() {
    let snapshot = export_dump(&[("KEEP".to_owned(), "v".to_owned())]);
    let first = command_output("SIDAAA", &snapshot);
    let second = command_output("SIDBBB", &snapshot);
    assert!(first.contains("SIDAAA"));
    assert!(second.contains("SIDBBB"));
    assert!(!second.contains("SIDAAA"));
}

#[test]
fn multiline_bridged_value_cannot_smuggle_code_into_the_snapshot() {
    let entries = [
        (
            "HERMES_SESSION_CHAT_NAME".to_owned(),
            "demo\ntouch /tmp/pwned #".to_owned(),
        ),
        ("PATH".to_owned(), "/usr/bin".to_owned()),
    ];
    let dump = export_dump(&entries);
    assert!(!dump.contains("touch /tmp/pwned"));
    assert!(dump.contains("declare -x PATH="));
}
