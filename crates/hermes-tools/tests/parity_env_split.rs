//! Parity oracles for `approval/detection/env_split.py` @ a6d60ed.
//! Upstream vectors live in
//! `tests/approval/test_approval_deny_rules.py:152-169` (`_split_env_string`
//! table) plus the `env -S` deny-rule projections exercised through
//! `_match_user_deny_rule`.

use hermes_tools::env_split::{env_split_payload, split_env_string};

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| word.to_string()).collect()
}

#[test]
fn split_env_string_keeps_gnu_escapes_as_data() {
    // test_approval_deny_rules.py:154-163 table.
    let cases: &[(&str, &[&str])] = &[
        (r"a\_b", &["a", "b"]),
        (r#""a\_b""#, &["a b"]),
        (r"'a\_b'", &[r"a\_b"]),
        (r"a\cb ignored", &["a"]),
        ("a # ignored", &["a"]),
        ("a#b", &["a#b"]),
        (r"\#a", &["#a"]),
        (r"\${NAME}", &["${NAME}"]),
        ("'${NAME}'", &["${NAME}"]),
        (r"'a\'b'", &["a'b"]),
        (r"'a\\b'", &[r"a\b"]),
        (r#"a\"b"#, &["a\"b"]),
        ("\"\" a", &["", "a"]),
        ("a\\fb", &["a\x0Cb"]),
    ];
    for (literal, expected) in cases {
        assert_eq!(
            split_env_string(literal),
            Some(strings(expected)),
            "literal {literal:?}"
        );
    }
    for (key, value) in [('f', '\u{000C}'), ('n', '\n'), ('r', '\r'), ('t', '\t'), ('v', '\u{000B}')] {
        assert_eq!(
            split_env_string(&format!(r"a\{key}b")),
            Some(vec![format!("a{value}b")]),
            "escape {key}"
        );
    }
}

#[test]
fn split_env_string_rejects_unresolved_or_broken_literals() {
    for unresolved in ['${NAME}'.to_string(), '"${NAME}"'.to_string(), r#""a\cb""#.to_string(), r"a\qb".to_string(), "'unclosed".to_string()] {
        assert_eq!(split_env_string(&unresolved), None, "{unresolved:?}");
    }
    // Double-quoted `$` fails closed too; single quotes keep it literal.
    assert_eq!(split_env_string(r#""a$b""#), None);
    assert_eq!(split_env_string("trailing\\"), None);
}

#[test]
fn env_split_payload_projects_plain_and_quoted_forms() {
    assert_eq!(
        env_split_payload(&strings(&["env", "-S", "git status"])),
        Some("git status".to_string())
    );
    assert_eq!(
        env_split_payload(&strings(&["env", "-S", "'git' status"])),
        Some("git status".to_string())
    );
    assert_eq!(
        env_split_payload(&strings(&["env", "-Sgit status"])),
        Some("git status".to_string())
    );
    assert_eq!(
        env_split_payload(&strings(&["env", "--split-string=git status"])),
        Some("git status".to_string())
    );
}

#[test]
fn env_split_payload_skips_valued_options_and_stops_at_program() {
    // `-u NAME` owns the next word; `-S` then carries the command.
    assert_eq!(
        env_split_payload(&strings(&["env", "-u", "FOO", "-S", "git status"])),
        Some("git status".to_string())
    );
    // No split-string option: nothing to project.
    assert_eq!(env_split_payload(&strings(&["env", "-u", "FOO", "git"])), None);
    assert_eq!(env_split_payload(&strings(&["env", "git"])), None);
    // A bare program word ends the option scan.
    assert_eq!(env_split_payload(&strings(&["env", "--", "-S"])), None);
}

#[test]
fn env_split_payload_fails_closed_on_bad_literal() {
    assert_eq!(
        env_split_payload(&strings(&["env", "-S", "${NAME}"])),
        None
    );
    assert_eq!(
        env_split_payload(&strings(&["env", "-S", "'unclosed"])),
        None
    );
}
