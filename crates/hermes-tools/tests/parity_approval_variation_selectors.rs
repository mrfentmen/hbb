//! Parity oracles for `approval/detection/variation_selectors.py` @ a6d60ed.
//! Derived from `tests/approval/test_approval_variation_selectors.py`:
//! selectors after an ordinary letter or digit hide data and are flagged,
//! emoji presentation (selector after an emoji-capable code point) and ZWJ
//! sequences are ordinary text and pass. Upstream asserts through
//! `detect_dangerous_command`; that caller lives in
//! `approval.detection.patterns` (another lane), so these tests assert the
//! matcher it consults: `contains_hidden_variation_selector`.

use hermes_tools::approval_variation_selectors::{
    contains_hidden_variation_selector, find_hidden_variation_selector,
    is_emoji_presentation_base, is_variation_selector,
};

// Upstream `test_selector_after_ordinary_character_is_flagged`.
#[test]
fn selector_after_ordinary_character_is_flagged() {
    for command in [
        "printf 'a\u{fe0f}'",
        "echo 'x\u{e0100}'",
        "echo '7\u{fe0f}'",
        "echo 'id\u{fe00}'",
        "cat 'notes\u{e01ef}.txt'",
        "\u{fe0f}ls",
        // A second selector after an emoji's own VS16 is not presentation.
        "echo '\u{2764}\u{fe0f}\u{fe0f}'",
        // The keycap exemption needs the whole sequence: VS16 alone, or
        // VS15 + keycap, after a digit is still flagged.
        "echo 'a\u{fe0f}\u{20e3}'",
        "echo '1\u{fe0e}\u{20e3}'",
    ] {
        assert!(
            contains_hidden_variation_selector(command),
            "hidden selector missed in {command:?}"
        );
        assert!(
            find_hidden_variation_selector(command).is_some(),
            "search miss in {command:?}"
        );
    }
}

// Upstream `test_emoji_presentation_and_plain_text_pass`.
#[test]
fn emoji_presentation_and_plain_text_pass() {
    for command in [
        "echo 'I \u{2764}\u{fe0f} this'",
        "ls '\u{1f5de}\u{fe0f} Journal/'",
        "ls '\u{2139}\u{fe0f} Info/' '\u{25b6}\u{fe0f} Media/' '\u{2b05}\u{fe0f} Back/' '\u{24c2}\u{fe0f} Metro/'",
        "echo '\u{a9}\u{fe0f} 2026 \u{2122}\u{fe0f}'",
        "echo '\u{263a}\u{fe0e}'",
        "echo '\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467} family'",
        "echo '\u{1f3f3}\u{fe0f}\u{200d}\u{1f308}'",
        "echo '\u{1f1ef}\u{1f1f5}'",
        // Keycap emoji: digit, # or * + VS16 + COMBINING ENCLOSING KEYCAP.
        "echo 'step 1\u{fe0f}\u{20e3} then 2\u{fe0f}\u{20e3}'",
        "echo '#\u{fe0f}\u{20e3} *\u{fe0f}\u{20e3} 0\u{fe0f}\u{20e3}'",
        "echo '\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{30c6}\u{30ad}\u{30b9}\u{30c8}'",
    ] {
        assert!(
            !contains_hidden_variation_selector(command),
            "false positive in {command:?}"
        );
        assert!(
            find_hidden_variation_selector(command).is_none(),
            "search false positive in {command:?}"
        );
    }
}

// Upstream `test_hidden_selector_is_its_own_content_key_after_another_rule`:
// the matcher fires independently of rule order, so a hidden selector is
// still reported when another rule matches first.
#[test]
fn hidden_selector_reported_alongside_other_content() {
    assert!(contains_hidden_variation_selector(
        "rm -rf /tmp/x; printf 'a\u{fe0f}'"
    ));
    assert!(!contains_hidden_variation_selector("rm -rf /tmp/x"));
}

#[test]
fn base_and_selector_classes_match_upstream() {
    // Emoji-presentation bases: BMP singletons and both emoji blocks.
    for c in [
        '\u{a9}', '\u{ae}', '\u{2139}', '\u{2764}', '\u{263a}', '\u{25b6}', '\u{2b05}', '\u{24c2}',
        '\u{1f5de}', '\u{1f000}', '\u{1faff}', '\u{2600}', '\u{27bf}',
    ] {
        assert!(is_emoji_presentation_base(c), "{c:?} must be a base");
    }
    // Digits, # and * are deliberately absent: a selector after them hides.
    for c in ['0', '7', '#', '*', 'a'] {
        assert!(!is_emoji_presentation_base(c), "{c:?} must not be a base");
    }
    assert!(is_variation_selector('\u{fe00}'));
    assert!(is_variation_selector('\u{fe0f}'));
    assert!(is_variation_selector('\u{e0100}'));
    assert!(is_variation_selector('\u{e01ef}'));
    assert!(!is_variation_selector('a'));
    assert!(!is_variation_selector('\u{20e3}'));
}
