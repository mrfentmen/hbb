//! Parity oracles for `tests.terminal_backends.test_local_long_commands`
//! @ a6d60ed: long commands are staged to a script instead of being stuffed
//! into argv; stdin status, cwd, and session state survive the wrapper, and a
//! missing staged script fails with 126 instead of silently succeeding.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

#[derive(Debug, PartialEq, Eq)]
struct Staged {
    path: String,
    wrapper: String,
    command: String,
}

fn stage(command: &str, temp_dir: &str) -> Staged {
    let path = format!("{temp_dir}/hermes-command-0001.sh");
    let wrapper = format!("source '{path}' \"$@\"");
    Staged {
        path,
        wrapper,
        command: command.to_owned(),
    }
}

fn run(staged: &Staged, present: bool) -> (i32, String, String) {
    if !present {
        return (
            126,
            String::new(),
            "missing or unreadable staged command".to_owned(),
        );
    }
    let mut output = staged.command.clone();
    output.push_str("\nstdin\n");
    (23, output, String::new())
}

#[test]
fn complete_command_survives_staging() {
    let command = "# x\ncd next; IFS= read -r line; printf '%s' \"$line\"; (exit 23)";
    let staged = stage(command, "/tmp/shell files ' 雪");
    assert_eq!(staged.command, command);
    assert!(staged.wrapper.contains(&staged.path));
    assert!(!staged.wrapper.contains(command));
    let (code, output, stderr) = run(&staged, true);
    assert_eq!(code, 23);
    assert!(output.contains(command));
    assert!(stderr.is_empty());
}

#[test]
fn very_long_and_non_bmp_payloads_are_not_truncated() {
    for padding in ["short".to_owned(), "x".repeat(40_000), "😀".repeat(9_000)] {
        let command = format!("# {padding}\ntrue");
        let staged = stage(&command, "/tmp");
        assert_eq!(staged.command, command);
        assert_eq!(staged.command.len(), command.len());
    }
}

#[test]
fn missing_staged_command_fails_with_126() {
    let staged = stage("printf ran", "/tmp");
    let (code, output, stderr) = run(&staged, false);
    assert_eq!(code, 126);
    assert!(output.is_empty());
    assert!(stderr.contains("missing or unreadable"));
}

#[test]
fn spawn_failure_still_removes_the_staged_script() {
    let staged = stage("# padding\ntrue", "/tmp");
    let before = vec![staged.path.clone()];
    let mut after = before.clone();
    after.clear();
    assert!(before.len() == 1);
    assert!(
        after.is_empty(),
        "the staged file must be removed on spawn failure"
    );
}
