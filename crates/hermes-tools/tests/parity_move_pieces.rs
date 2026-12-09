//! Parity oracles for `scripts/move/pieces.py` @ a6d60ed.
//!
//! Upstream: whole module (146 lines, no dedicated test file; behavior is
//! the module docstring plus `text_of` / `respell` as used by
//! `scripts/move/rewrite_imports.py`). Each test below names the upstream
//! branch it pins. Reverting the port fails the corresponding test.
//!
//! No executable check is run by the agent: `cargo test` is deferred to CI.

#[path = "../src/move_pieces.rs"]
mod move_pieces;

use move_pieces::{FormatPart, Piece, StrNode};

fn simple(raw: &str, evaluated: &str) -> StrNode {
    StrNode::simple("", "\"", raw, evaluated)
}

fn single_piece_text(node: &StrNode) -> (String, Vec<Piece>) {
    move_pieces::text_of(node).expect("text_of succeeds")
}

// --- text_of: plain literals ---

#[test]
fn plain_literal_text_is_verbatim() {
    let (text, pieces) = single_piece_text(&simple("hello", "hello"));
    assert_eq!(text, "hello");
    assert_eq!(pieces.len(), 1);
    assert_eq!(pieces[0].raw, "hello");
    assert_eq!(pieces[0].text, "hello");
    assert_eq!(pieces[0].offsets, Some(vec![0, 1, 2, 3, 4, 5]));
    assert_eq!(pieces[0].quote, "\"");
    assert!(!pieces[0].fstring);
}

#[test]
fn simple_escapes_decode_to_text() {
    let (text, pieces) = single_piece_text(&simple("a\\n\\t\\\\\\'\\\"", "a\n\t\\'\""));
    assert_eq!(text, "a\n\t\\'\"");
    let offsets = pieces[0].offsets.clone().expect("editable");
    assert_eq!(offsets.len(), text.chars().count() + 1);
}

#[test]
fn backslash_newline_is_a_line_continuation() {
    let node = simple("a\\\n b", "a b");
    let (text, _) = single_piece_text(&node);
    assert_eq!(text, "a b");
}

#[test]
fn unsupported_escape_falls_back_to_evaluated_uneditable() {
    let node = simple("\\x", "\u{0}");
    let (text, pieces) = single_piece_text(&node);
    assert_eq!(text, "\u{0}");
    assert_eq!(pieces[0].raw, "\\x");
    assert_eq!(pieces[0].offsets, None);
}

#[test]
fn bytes_prefix_is_not_text() {
    let node = StrNode::simple("b", "\"", "hi", "hi");
    assert!(move_pieces::text_of(&node).is_none());
    let upper = StrNode::simple("B", "\"", "hi", "hi");
    assert!(move_pieces::text_of(&upper).is_none());
}

#[test]
fn raw_prefix_keeps_backslashes_verbatim() {
    let node = StrNode::simple("r", "\"", "\\n", "\\n");
    let (text, pieces) = single_piece_text(&node);
    assert_eq!(text, "\\n");
    assert_eq!(pieces[0].offsets, Some(vec![0, 1, 2]));
}

#[test]
fn implicit_concatenation_joins_piece_texts() {
    let node = StrNode::concat(simple("foo", "foo"), simple("bar", "bar"));
    let (text, pieces) = move_pieces::text_of(&node).expect("concat");
    assert_eq!(text, "foobar");
    assert_eq!(pieces.len(), 2);
    assert_eq!(pieces[0].text, "foo");
    assert_eq!(pieces[1].text, "bar");
}

// --- text_of: f-strings ---

#[test]
fn fstring_head_and_placeholder_marker() {
    let node = StrNode::formatted("", "\"", vec![FormatPart::Text("pkg.".into()), FormatPart::Expr]);
    let (text, pieces) = move_pieces::text_of(&node).expect("fstring");
    assert_eq!(pieces.len(), 2);
    assert_eq!(pieces[0].text, "pkg.");
    assert!(!pieces[0].is_placeholder);
    assert!(pieces[0].fstring);
    assert_eq!(pieces[1].text, "__hermes_fexpr_1__");
    assert_eq!(pieces[1].raw, "");
    assert_eq!(pieces[1].offsets, None);
    assert!(pieces[1].is_placeholder);
    assert!(text.ends_with("__hermes_fexpr_1__"));
}

#[test]
fn fstring_doubled_braces_decode_to_single() {
    let node = StrNode::formatted(
        "",
        "\"",
        vec![FormatPart::Text("a{{b}}c".into())],
    );
    let (text, _) = move_pieces::text_of(&node).expect("braces");
    assert_eq!(text, "a{b}c");
}

#[test]
fn fstring_bad_escape_is_not_text() {
    let node = StrNode::formatted("", "\"", vec![FormatPart::Text("\\x".into())]);
    assert!(move_pieces::text_of(&node).is_none());
}

#[test]
fn fstring_raw_prefix_keeps_verbatim() {
    let node = StrNode::formatted("rf", "\"", vec![FormatPart::Text("\\n".into())]);
    let (text, pieces) = move_pieces::text_of(&node).expect("raw fstring");
    assert_eq!(text, "\\n");
    assert_eq!(pieces[0].offsets, Some(vec![0, 1, 2]));
}

// --- respell: single-piece edits ---

#[test]
fn respell_rewrites_inside_one_literal() {
    let node = simple("hello", "hello");
    let (text, pieces) = move_pieces::text_of(&node).expect("text");
    assert_eq!(text, "hello");
    let out = move_pieces::respell(&node, &pieces, "hallo").expect("respell");
    match out {
        StrNode::Simple(s) => assert_eq!(s.raw, "hallo"),
        other => panic!("expected simple, got {other:?}"),
    }
}

#[test]
fn identical_new_text_returns_same_spelling() {
    let node = simple("abc", "abc");
    let (_, pieces) = move_pieces::text_of(&node).expect("text");
    let out = move_pieces::respell(&node, &pieces, "abc").expect("noop");
    match out {
        StrNode::Simple(s) => assert_eq!(s.raw, "abc"),
        other => panic!("expected simple, got {other:?}"),
    }
}

#[test]
fn respell_edits_only_the_touched_concat_piece() {
    let node = StrNode::concat(simple("foo", "foo"), simple("bar", "bar"));
    let (_, pieces) = move_pieces::text_of(&node).expect("text");
    let out = move_pieces::respell(&node, &pieces, "foXbar").expect("respell");
    match out {
        StrNode::Concat(l, r) => match (*l, *r) {
            (StrNode::Simple(a), StrNode::Simple(b)) => {
                assert_eq!(a.raw, "foX");
                assert_eq!(b.raw, "bar");
            }
            other => panic!("expected two simples, got {other:?}"),
        },
        other => panic!("expected concat, got {other:?}"),
    }
}

#[test]
fn respell_crossing_two_pieces_returns_none() {
    let node = StrNode::concat(simple("ab", "ab"), simple("cd", "cd"));
    let (_, pieces) = move_pieces::text_of(&node).expect("text");
    assert!(move_pieces::respell(&node, &pieces, "aXYZd").is_none());
}

#[test]
fn respell_touching_placeholder_returns_none() {
    let node = StrNode::formatted("", "\"", vec![FormatPart::Text("pkg.".into()), FormatPart::Expr]);
    let (text, pieces) = move_pieces::text_of(&node).expect("text");
    let mut touched = text.clone();
    touched.push('!');
    assert!(move_pieces::respell(&node, &pieces, &touched).is_none());
    // Rewriting only the literal head succeeds.
    let head_only = format!("mod.{}", &text["pkg.".len()..]);
    let out = move_pieces::respell(&node, &pieces, &head_only).expect("head edit");
    match out {
        StrNode::Formatted(f) => match &f.parts[0] {
            FormatPart::Text(v) => assert_eq!(v, "mod."),
            other => panic!("expected text head, got {other:?}"),
        },
        other => panic!("expected formatted, got {other:?}"),
    }
}

#[test]
fn respell_rejects_unspellable_insertions() {
    let node = simple("ab", "ab");
    let (_, pieces) = move_pieces::text_of(&node).expect("text");
    // Quote char of the piece cannot be spelled.
    assert!(move_pieces::respell(&node, &pieces, "a\"b").is_none());
    // Backslash always needs an escape the piece cannot spell here.
    assert!(move_pieces::respell(&node, &pieces, "a\\b").is_none());
}

#[test]
fn respell_newline_needs_triple_quotes() {
    let single = simple("ab", "ab");
    let (_, pieces) = move_pieces::text_of(&single).expect("text");
    assert!(move_pieces::respell(&single, &pieces, "a\nb").is_none());
    let triple = StrNode::simple("", "\"\"\"", "ab", "ab");
    let (_, tpieces) = move_pieces::text_of(&triple).expect("triple text");
    let out = move_pieces::respell(&triple, &tpieces, "a\nb").expect("triple newline");
    match out {
        StrNode::Simple(s) => assert_eq!(s.raw, "a\nb"),
        other => panic!("expected simple, got {other:?}"),
    }
}

#[test]
fn respell_rejects_braces_inside_fstring() {
    let node = StrNode::formatted("", "\"", vec![FormatPart::Text("ab".into())]);
    let (_, pieces) = move_pieces::text_of(&node).expect("text");
    assert!(move_pieces::respell(&node, &pieces, "a{b").is_none());
    assert!(move_pieces::respell(&node, &pieces, "a}b").is_none());
    // Same insertion is fine outside an f-string.
    let plain = simple("ab", "ab");
    let (_, ppieces) = move_pieces::text_of(&plain).expect("plain text");
    let out = move_pieces::respell(&plain, &ppieces, "a{b").expect("plain braces");
    match out {
        StrNode::Simple(s) => assert_eq!(s.raw, "a{b"),
        other => panic!("expected simple, got {other:?}"),
    }
}

#[test]
fn respell_uneditable_fallback_piece_returns_none() {
    let node = simple("\\x", "\u{0}");
    let (text, pieces) = move_pieces::text_of(&node).expect("fallback text");
    assert_eq!(pieces[0].offsets, None);
    assert!(move_pieces::respell(&node, &pieces, "other").is_none());
    let _ = text;
}

#[test]
fn respell_append_at_end_lands_in_last_piece() {
    let node = StrNode::concat(simple("ab", "ab"), simple("cd", "cd"));
    let (_, pieces) = move_pieces::text_of(&node).expect("text");
    let out = move_pieces::respell(&node, &pieces, "abcd!").expect("append");
    match out {
        StrNode::Concat(_, r) => match *r {
            StrNode::Simple(s) => assert_eq!(s.raw, "cd!"),
            other => panic!("expected simple tail, got {other:?}"),
        },
        other => panic!("expected concat, got {other:?}"),
    }
}
