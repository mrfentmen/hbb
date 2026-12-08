//! Rust parity test for `agent/redact_pattern_shape.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream has no dedicated test file (its consumers are
//! agent/redact.py's two gates at lines 1841-1845), so the tests derive from
//! the module source and its docstring examples.

use hermes_agent::redact_pattern_shape::{
    pattern_structure, skip_char_class, unbounded_quantifier_follows,
};

// TIER: unit — mirrors the docstring's examples: a top-level alternation
// defeats the literal-prefix guarantee; a grouped alternation does not.
// PARITY: agent/redact_pattern_shape.py lines 28-30
#[test]
fn top_level_alternation_defeats_the_prefix_guarantee() {
    assert_eq!(pattern_structure("ab|.*"), (true, false));
    assert_eq!(pattern_structure("ab(?:x|y)"), (false, false));
    assert_eq!(pattern_structure("abc"), (false, false));
}

// TIER: unit — the canonical ReDoS shapes: an unbounded quantifier on a group
// containing one. Bounded groups and single-level repeats stay linear.
// PARITY: agent/redact_pattern_shape.py lines 30-31
#[test]
fn nested_unbounded_repeats_are_the_redos_shape() {
    assert_eq!(pattern_structure("(a+)+"), (false, true));
    assert_eq!(pattern_structure("(a{2,})+"), (false, true));
    assert_eq!(pattern_structure("(a{2})+"), (false, false));
    assert_eq!(pattern_structure("(a|b)+"), (false, false));
    assert_eq!(pattern_structure("a{2,}"), (false, false));
    assert_eq!(pattern_structure("(a)+"), (false, false));
}

// TIER: unit — the escapes and char classes hide alternations and
// quantifiers from the structural scan.
// PARITY: agent/redact_pattern_shape.py lines 33-35 (the escape/class skips)
#[test]
fn escapes_and_char_classes_are_skipped() {
    assert_eq!(pattern_structure(r"a\|b"), (false, false));
    assert_eq!(pattern_structure(r"\|ab|.*"), (true, false));
    assert_eq!(pattern_structure("[a|b]+c"), (false, false));
    assert_eq!(pattern_structure(r"[\]]|.*"), (true, false));
}

// TIER: unit — skip_char_class: a leading `]` is literal; a backslash atom
// skips both bytes; an unterminated class runs to the end.
// PARITY: agent/redact_pattern_shape.py lines 4-9
#[test]
fn char_class_scanner_rules() {
    assert_eq!(skip_char_class("[]a]x", 0), 4);
    assert_eq!(skip_char_class("[a\\]b]x", 0), 6);
    assert_eq!(skip_char_class("[ab", 0), 3);
    assert_eq!(skip_char_class("x[ab]", 1), 5);
}

// TIER: unit — unbounded_quantifier_follows: `*`/`+` are open; `{m,}` is
// open; `{m}`/`{m,n}`/`{,m}` are not; a missing `}` is not a quantifier.
// PARITY: agent/redact_pattern_shape.py lines 12-22
#[test]
fn quantifier_classifier() {
    for (pattern, at) in [("a*", 1), ("a+", 1), ("a{2,}", 1), ("x{3,}y", 1)] {
        assert!(unbounded_quantifier_follows(pattern, at), "{pattern}");
    }
    for (pattern, at) in ["a{2}", "a{2,5}", "a{,2}", "a{", "a{2", "ab"] {
        assert!(
            !unbounded_quantifier_follows(pattern, 1),
            "{pattern}"
        );
    }
    assert!(!unbounded_quantifier_follows("a", 5));
}

// TIER: unit — an unmatched `)` is tolerated (the pop guard); the group
// membership propagates outward ((a+)+ inside another group stays nested).
// PARITY: agent/redact_pattern_shape.py lines 42-48
#[test]
fn pop_guard_and_nested_propagation() {
    assert_eq!(pattern_structure("a)b+"), (false, false));
    assert_eq!(pattern_structure("((a+)+)"), (false, true));
    assert_eq!(pattern_structure("(?:a+)+"), (false, true));
}
