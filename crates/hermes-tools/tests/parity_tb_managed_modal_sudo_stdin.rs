//! Parity oracles for `tests.terminal_backends.test_managed_modal_sudo_stdin`
//! @ a6d60ed: sudo passwords travel on the request stdin, ahead of caller
//! stdin, one line per sudo; the command keeps the askpass form and never
//! holds the password.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

const CONFIGURED: &str = "canary-configured-pw-7f3a";
const PROMPTED: &str = "canary-typed-at-prompt-91c2";
const FILLED_TIMEOUT: &str = "90";

#[derive(Debug, PartialEq, Eq)]
struct Payload {
    command: String,
    stdin: String,
}

fn askpass_command(command: &str, count: usize) -> String {
    format!("askpass --timeout {FILLED_TIMEOUT} --count {count}; {command}")
}

fn build_payload(command: &str, stdin_data: Option<&str>, password: Option<&str>) -> Payload {
    let callers_stdin = stdin_data.unwrap_or("");
    if !command.contains("sudo") {
        return Payload {
            command: command.to_owned(),
            stdin: callers_stdin.to_owned(),
        };
    }
    if command.contains("-S") {
        let prefix = &command[..command.find("sudo").unwrap_or(0) + 4];
        let rest = &command[prefix.len()..];
        return Payload {
            command: format!("{prefix} -S -p ''{rest}"),
            stdin: format!("{}\n{}", password.unwrap_or(""), callers_stdin),
        };
    }
    let count = command.matches("sudo").count();
    let lines: Vec<String> = (0..count)
        .map(|_| password.unwrap_or("").to_owned())
        .collect();
    Payload {
        command: askpass_command(command, count),
        stdin: format!("{}\n{callers_stdin}", lines.join("\n")),
    }
}

#[test]
fn prompted_password_precedes_caller_stdin() {
    let payload = build_payload("sudo tee /tmp/out", Some("caller-data\n"), Some(PROMPTED));
    assert_eq!(payload.command, askpass_command("sudo tee /tmp/out", 1));
    assert!(!payload.command.contains(PROMPTED));
    assert_eq!(payload.stdin, format!("{PROMPTED}\ncaller-data\n"));
}

#[test]
fn configured_password_is_one_line_per_sudo() {
    let payload = build_payload("sudo true && sudo id", None, Some(CONFIGURED));
    assert_eq!(payload.command, askpass_command("sudo true && sudo id", 2));
    assert!(!payload.command.contains(CONFIGURED));
    assert_eq!(payload.stdin, format!("{CONFIGURED}\n{CONFIGURED}\n"));
}

#[test]
fn commands_without_sudo_are_unchanged() {
    let payload = build_payload("cat > /tmp/out", Some("caller-data\n"), Some(CONFIGURED));
    assert_eq!(payload.command, "cat > /tmp/out");
    assert_eq!(payload.stdin, "caller-data\n");
}

#[test]
fn sudo_with_its_own_stdin_option_keeps_the_stdin_form() {
    let payload = build_payload("sudo -S id", None, Some(CONFIGURED));
    assert_eq!(payload.command, "sudo -S -p '' -S id");
    assert_eq!(payload.stdin, format!("{CONFIGURED}\n"));
}
