//! Parity oracles for `approval/detection/shell_tokens.py` @ a6d60ed.
//!
//! Upstream has one direct test file touching this module:
//! `tests/approval/test_approval_grep_in_substitution.py` (the canonical
//! `sed -n "$(grep … | cut …)"` shape, the unbalanced-quoting fail-closed
//! case, and the backtick-operand benign shape). Cases below mirror those
//! assertions against `shell_tokens_with_spans` / `backtick_end_from`
//! directly; `detect_hardline_command` itself belongs to the future
//! `patterns` port, not this module.

use hermes_tools::shell_tokens::{backtick_end_from, shell_tokens_with_spans};

fn values(segment: &str, start: usize) -> Option<Vec<(String, bool)>> {
    shell_tokens_with_spans(segment, start).map(|tokens| {
        tokens
            .into_iter()
            .map(|t| (t.value, t.quoted))
            .collect()
    })
}

#[test]
fn canonical_nested_grep_stops_at_pipe() {
    // Docstring canonical shape: the simple command starting at the grep ends
    // at the unquoted `|`; the enclosing `"` never enters the lex.
    let segment = "grep -n X f | cut -d: -f1";
    let tokens = shell_tokens_with_spans(segment, 0).expect("must lex");
    let words: Vec<&str> = tokens.iter().map(|t| t.value.as_str()).collect();
    assert_eq!(words, vec!["grep", "-n", "X", "f"]);
    let pipe = segment.find('|').unwrap();
    assert_eq!(tokens.last().unwrap().end, pipe - 1);
    assert!(tokens.iter().all(|t| !t.quoted));
}

#[test]
fn substitution_paren_ends_simple_command() {
    let segment = "grep -c x f)";
    let tokens = shell_tokens_with_spans(segment, 0).expect("must lex");
    let words: Vec<&str> = tokens.iter().map(|t| t.value.as_str()).collect();
    assert_eq!(words, vec!["grep", "-c", "x", "f"]);
    assert_eq!(tokens.last().unwrap().end, segment.find(')').unwrap());
}

#[test]
fn semicolon_and_newline_end_simple_command() {
    let semi = shell_tokens_with_spans("grep -n foo bar; echo done", 0).expect("must lex");
    assert_eq!(semi.len(), 4);
    assert_eq!(semi[3].value, "bar");

    let nl = shell_tokens_with_spans("grep x f\nreboot", 0).expect("must lex");
    let words: Vec<&str> = nl.iter().map(|t| t.value.as_str()).collect();
    assert_eq!(words, vec!["grep", "x", "f"]);
}

#[test]
fn unmatched_backtick_closes_enclosing_substitution() {
    // A backtick with no later closer ends the command sitting inside it.
    let segment = "grep x f`more";
    let tokens = shell_tokens_with_spans(segment, 0).expect("must lex");
    let words: Vec<&str> = tokens.iter().map(|t| t.value.as_str()).collect();
    assert_eq!(words, vec!["grep", "x", "f"]);
    assert_eq!(tokens.last().unwrap().end, segment.find('`').unwrap());
}

#[test]
fn backtick_operand_opened_after_start_is_not_a_closer() {
    // Upstream benign shape: `grep -e `echo needle` file` stays one lexable
    // command instead of ending at the operand's opening backtick.
    let segment = "grep -e `echo needle` file";
    let tokens = shell_tokens_with_spans(segment, 0).expect("must lex");
    assert!(tokens.iter().any(|t| t.value.contains("echo")));
    assert_eq!(tokens.first().unwrap().value, "grep");
    assert_eq!(tokens.last().unwrap().value, "file");
}

#[test]
fn genuinely_unbalanced_quoting_fails_closed() {
    // test_approval_grep_in_substitution.py: genuinely unbalanced quoting
    // still reports malformed.
    assert!(shell_tokens_with_spans("grep 'unterminated", 0).is_none());
    assert!(shell_tokens_with_spans("grep \"unterminated", 0).is_none());
}

#[test]
fn single_quoted_operand_is_inert_data() {
    // `grep -F 'sudo reboot' notes.md`: the quoted pattern is data.
    let tokens = shell_tokens_with_spans("grep -F 'sudo reboot' notes.md", 0).expect("must lex");
    assert_eq!(tokens.len(), 3);
    assert_eq!(tokens[2].value, "notes.md");
    assert!(!tokens[2].quoted);
    assert_eq!(tokens[1].value, "sudo reboot");
    assert!(tokens[1].quoted);
}

#[test]
fn double_quoted_operand_stays_executable() {
    let got = values("grep \"x\" f", 0).expect("must lex");
    assert_eq!(
        got,
        vec![
            ("grep".to_string(), false),
            ("x".to_string(), false),
            ("f".to_string(), false),
        ]
    );
}

#[test]
fn equals_quote_suffix_is_inert() {
    // `inert` covers `raw.contains("='") && raw.ends_with("'")`.
    let tokens = shell_tokens_with_spans("grep --foo='bar' f", 0).expect("must lex");
    assert_eq!(tokens.len(), 2);
    assert_eq!(tokens[0].value, "--foo=bar");
    assert!(tokens[0].quoted);
}

#[test]
fn dangling_backslash_is_malformed() {
    assert!(shell_tokens_with_spans("grep foo\\", 0).is_none());
}

#[test]
fn dollar_paren_nesting_does_not_end_command() {
    let tokens = shell_tokens_with_spans("grep $(echo x) f", 0).expect("must lex");
    let words: Vec<&str> = tokens.iter().map(|t| t.value.as_str()).collect();
    assert_eq!(words, vec!["grep", "$(echo", "x)", "f"]);
}

#[test]
fn empty_tail_lexes_empty() {
    let segment = "grep x";
    assert_eq!(
        shell_tokens_with_spans(segment, segment.len()).unwrap(),
        vec![]
    );
}

#[test]
fn backtick_end_skips_escaped_backtick() {
    let segment = "`a\\`b`";
    assert_eq!(backtick_end_from(segment, 0), Some(5));
    assert_eq!(backtick_end_from("grep x f`more", 8), None);
    assert_eq!(backtick_end_from("short", 99), None);
}
