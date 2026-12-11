//! Parity oracles for `scripts/keystroke_diagnostic.py` @ a6d60ed.
//! Upstream ships no direct test; the contract is the script body itself:
//! `_header`, `_render_text` (`_HISTORY[-20:]`), the `_on_any` line format,
//! and the `c-q` / `c-c` quit bindings. Terminal I/O (`Application.run()`)
//! is a caller-provided seam and is not exercised here.

use hermes_tools::keystroke_diagnostic::{
    format_key_press, format_keystroke, handle_keystroke, header_lines, is_newline_key,
    is_quit_key, python_repr, record_keystroke, render_text, KeyPress, KeystrokeApp,
    CTRL_ENTER_KEY, ENTER_KEY, HISTORY_LIMIT, QUIT_KEYS,
};

struct TestApp {
    invalidated: u32,
    exited: u32,
}

impl KeystrokeApp for TestApp {
    fn invalidate(&mut self) {
        self.invalidated += 1;
    }
    fn exit(&mut self) {
        self.exited += 1;
    }
}

#[test]
fn header_has_three_lines_plus_blank() {
    let header = header_lines();
    assert_eq!(header.len(), 4);
    assert!(header[0].contains("Keystroke diagnostic"));
    assert!(header[1].contains("Enter"));
    assert!(header[2].contains("Ctrl+Q or Ctrl+C"));
    assert_eq!(header[3], "");
}

#[test]
fn render_text_joins_header_and_history() {
    let history = vec!["key='c-m' data='\\r'".to_string()];
    let text = render_text(&history);
    let lines: Vec<&str> = text.split('\n').collect();
    assert_eq!(lines.len(), 5);
    assert_eq!(lines[4], "key='c-m' data='\\r'");
}

#[test]
fn render_text_shows_only_last_twenty() {
    let history: Vec<String> = (0..25).map(|i| format!("line-{i}")).collect();
    let text = render_text(&history);
    let lines: Vec<&str> = text.split('\n').collect();
    assert_eq!(lines.len(), 4 + HISTORY_LIMIT);
    assert_eq!(lines[4], "line-5");
    assert_eq!(lines[4 + HISTORY_LIMIT - 1], "line-24");
}

#[test]
fn python_repr_quotes_like_upstream() {
    assert_eq!(python_repr("c-j"), "'c-j'");
    assert_eq!(python_repr("\n"), "'\\n'");
    assert_eq!(python_repr("\r"), "'\\r'");
    assert_eq!(python_repr("\t"), "'\\t'");
    assert_eq!(python_repr("a'b\\c"), "'a\\'b\\\\c'");
    assert_eq!(python_repr("\x1b[A"), "'\\x1b[A'");
}

#[test]
fn format_matches_upstream_ctrl_enter_example() {
    // Upstream docstring: Ctrl+Enter on Windows Terminal + PowerShell prints
    // key=<Keys.ControlJ: 'c-j'> data='\n'; the Rust caller passes the
    // identifier string, so the line is key='c-j' data='\n'.
    let press = KeyPress::new("c-j", "\n");
    assert_eq!(format_key_press(&press), "key='c-j' data='\\n'");
}

#[test]
fn format_sequence_joins_with_pipe() {
    let seq = vec![KeyPress::new("c-q", "\x11"), KeyPress::new("c-m", "\r")];
    assert_eq!(
        format_keystroke(&seq),
        "key='c-q' data='\\x11' | key='c-m' data='\\r'"
    );
    assert_eq!(format_keystroke(&[]), "");
}

#[test]
fn quit_keys_are_ctrl_q_and_ctrl_c() {
    assert_eq!(QUIT_KEYS, ["c-q", "c-c"]);
    assert!(is_quit_key("c-q"));
    assert!(is_quit_key("c-c"));
    assert!(is_quit_key("C-Q"));
    assert!(!is_quit_key("c-j"));
    assert!(!is_quit_key("c-m"));
    assert!(!is_quit_key(""));
}

#[test]
fn enter_variants_match_docstring() {
    assert_eq!(ENTER_KEY, "c-m");
    assert_eq!(CTRL_ENTER_KEY, "c-j");
    assert!(is_newline_key("c-m"));
    assert!(is_newline_key("c-j"));
    assert!(!is_newline_key("c-q"));
}

#[test]
fn record_appends_formatted_line() {
    let mut history = Vec::new();
    record_keystroke(&history, &[KeyPress::new("c-m", "\r")]);
    assert_eq!(history, vec!["key='c-m' data='\\r'".to_string()]);
}

#[test]
fn handle_regular_key_invalidates_without_exit() {
    let mut app = TestApp {
        invalidated: 0,
        exited: 0,
    };
    let mut history = Vec::new();
    let quit = handle_keystroke(&mut app, &mut history, &[KeyPress::new("c-m", "\r")]);
    assert!(!quit);
    assert_eq!(history.len(), 1);
    assert_eq!(app.invalidated, 1);
    assert_eq!(app.exited, 0);
}

#[test]
fn handle_quit_key_records_then_exits() {
    let mut app = TestApp {
        invalidated: 0,
        exited: 0,
    };
    let mut history = Vec::new();
    let quit = handle_keystroke(&mut app, &mut history, &[KeyPress::new("c-c", "\x03")]);
    assert!(quit);
    assert_eq!(history.len(), 1);
    assert_eq!(app.exited, 1);
    assert_eq!(app.invalidated, 0);
}

#[test]
fn multi_key_sequence_never_quits() {
    let mut app = TestApp {
        invalidated: 0,
        exited: 0,
    };
    let mut history = Vec::new();
    let seq = vec![KeyPress::new("c-q", "\x11"), KeyPress::new("x", "x")];
    let quit = handle_keystroke(&mut app, &mut history, &seq);
    assert!(!quit);
    assert_eq!(app.invalidated, 1);
    assert_eq!(app.exited, 0);
}
