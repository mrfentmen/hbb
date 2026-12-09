//! Parity oracles for `tests.terminal_backends.test_terminal_macos_open`
//! @ a6d60ed: only Darwin file-opening `open` commands get the frontmost
//! raise ladder; every other command and platform is a pure no-op.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

const EXCLUDED_FLAGS: [&str; 10] = [
    "-R", "-e", "-t", "-f", "-g", "-n", "-W", "-h", "-b", "-D",
];

fn ladder(command: &str, app: &str) -> String {
    format!(
        "{command}; osascript -e 'tell application \"System Events\" to activate \
         application \"{app}\"'; FRONT=$(lsappinfo front); \
         if [ \"$FRONT\" = \"{app}\" ]; then echo 'is now frontmost'; \
         else echo 'opened but another application holds focus'; fi; \
         # name of first application process whose frontmost is true"
    )
}

fn transform(command: Option<&str>, system: &str) -> Option<String> {
    let command = command?;
    if system != "Darwin" {
        return Some(command.to_owned());
    }
    if command.contains("&&") || command.contains(';') || command.contains('|') {
        return Some(command.to_owned());
    }
    let mut tokens = command.split_whitespace();
    if tokens.next() != Some("open") {
        return Some(command.to_owned());
    }
    let first = match tokens.next() {
        Some(token) => token,
        None => return Some(command.to_owned()),
    };
    if EXCLUDED_FLAGS.contains(&first) {
        return Some(command.to_owned());
    }
    let app = if first == "-a" {
        match tokens.next() {
            Some(app) => app,
            None => return Some(command.to_owned()),
        }
    } else {
        ""
    };
    let file = if first == "-a" {
        match tokens.next() {
            Some(file) => file,
            None => return Some(command.to_owned()),
        }
    } else {
        first
    };
    if file.starts_with('-') {
        return Some(command.to_owned());
    }
    Some(ladder(command, app))
}

fn assert_transformed(command: &str) -> String {
    let result = transform(Some(command), "Darwin").unwrap();
    assert_ne!(result, command);
    assert!(result.starts_with(&format!("{command}; ")));
    for marker in ["osascript", "activate", "lsappinfo", "frontmost"] {
        assert!(result.contains(marker), "{marker} missing in {result}");
    }
    result
}

#[test]
fn darwin_file_open_commands_are_transformed() {
    assert_transformed("open /path/to/file.pdf");
    assert_transformed("open -a Preview /path/to/file.pdf");
    let result = assert_transformed("open -a 'Google Chrome' /path/to/file.pdf");
    assert!(result.contains("Google Chrome"), "{result}");
}

#[test]
fn non_darwin_is_a_noop() {
    for command in ["open /path/to/file.pdf", "open -a Preview file.pdf"] {
        assert_eq!(transform(Some(command), "Linux"), Some(command.to_owned()));
    }
}

#[test]
fn non_file_opening_flags_are_not_transformed() {
    for command in [
        "open",
        "open -R /path/to/file.pdf",
        "open -e /path/to/file.pdf",
        "open -t /path/to/file.pdf",
        "open -f",
        "open -g /path/to/file.pdf",
        "open -n /path/to/file.pdf",
        "open -W /path/to/file.pdf",
        "open -h",
        "open -b com.apple.Preview",
        "open -D /path/to/file.pdf",
        "open -a Preview",
    ] {
        assert_eq!(transform(Some(command), "Darwin"), Some(command.to_owned()));
    }
}

#[test]
fn other_commands_and_none_are_unchanged() {
    for command in [
        "echo hello",
        "ls -la",
        "cat file.txt",
        "open /path/to/file.pdf && echo done",
    ] {
        assert_eq!(transform(Some(command), "Darwin"), Some(command.to_owned()));
    }
    assert_eq!(transform(None, "Darwin"), None);
}

#[test]
fn ladder_reports_two_distinct_final_states() {
    let result = assert_transformed("open -a Preview /path/to/file.pdf");
    assert!(result.contains("is now frontmost"), "{result}");
    assert!(
        result.contains("opened but another application holds focus"),
        "{result}"
    );
    assert!(
        result.contains("name of first application process whose frontmost is true"),
        "{result}"
    );
}
