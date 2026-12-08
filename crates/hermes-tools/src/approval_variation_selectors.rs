//! Hidden variation-selector matcher, ported from
//! `approval/detection/variation_selectors.py` @ a6d60ed.
//!
//! Upstream exposes `_EMOJI_RANGE` and `_HIDDEN_VARIATION_SELECTOR_RE` for
//! `:mod:approval.detection.patterns`. A selector (VS1-VS16 `U+FE00-U+FE0F`
//! or VS17-VS256 `U+E0100-U+E01EF`) after an ordinary letter or digit is the
//! hiding signal and is flagged; a selector after an emoji-presentation base
//! is ordinary text and passes. Digits, `#` and `*` are deliberately absent
//! from the base class: a selector after them is the hiding signal unless it
//! is the exact keycap sequence (digit/`#`/`*` + VS16 `U+FE0F` +
//! `U+20E3`). Matched on the RAW command: detection variants are
//! NFKC-folded, which turns `ℹ` + VS16 into `i` + VS16, so callers must pass
//! the raw string, not a normalized one.
//!
//! The upstream regex is a single-char lookbehind plus a keycap lookahead:
//! `(?<![bases])(?!(?<=[0-9#*])\ufe0f\u20e3)[selectors]`. The `regex` crate
//! has no look-around, so the matcher is a char walk with identical
//! semantics: at each selector, skip it when the previous char is a
//! presentation base, or when it is VS16 closing a keycap sequence.

/// True for the BMP singletons with the Unicode Emoji property plus the two
/// emoji blocks `U+1F000-U+1FAFF` and `U+2600-U+27BF`.
///
/// PARITY: `_EMOJI_PRESENTATION_BASES` (© ™ ℹ, arrows, ⌚ ▶ ⬅ ⭐ 〰 ㊗ …).
/// Digits, `#` and `*` are deliberately absent.
pub fn is_emoji_presentation_base(c: char) -> bool {
    matches!(c,
        '\u{a9}' | '\u{ae}' | '\u{203c}' | '\u{2049}' | '\u{2122}' | '\u{2139}'
        | '\u{2194}'..='\u{2199}' | '\u{21a9}' | '\u{21aa}'
        | '\u{231a}' | '\u{231b}' | '\u{2328}' | '\u{23cf}'
        | '\u{23e9}'..='\u{23f3}' | '\u{23f8}'..='\u{23fa}'
        | '\u{24c2}'
        | '\u{25aa}' | '\u{25ab}' | '\u{25b6}' | '\u{25c0}'
        | '\u{25fb}'..='\u{25fe}'
        | '\u{2934}' | '\u{2935}'
        | '\u{2b05}'..='\u{2b07}' | '\u{2b1b}' | '\u{2b1c}'
        | '\u{2b50}' | '\u{2b55}'
        | '\u{3030}' | '\u{303d}' | '\u{3297}' | '\u{3299}'
        | '\u{2600}'..='\u{27bf}'
        | '\u{1f000}'..='\u{1faff}')
}

/// True for variation selectors VS1-VS16 (`U+FE00-U+FE0F`) and VS17-VS256
/// (`U+E0100-U+E01EF`).
///
/// PARITY: the `[\ufe00-\ufe0f\U000e0100-\U000e01ef]` class.
pub fn is_variation_selector(c: char) -> bool {
    matches!(c, '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}')
}

/// Byte index of the first hidden variation selector, or `None`.
///
/// A selector is hidden unless the previous char is an emoji-presentation
/// base, or it is VS16 (`U+FE0F`) completing a keycap sequence
/// (`[0-9#*]` + VS16 + `U+20E3`).
///
/// PARITY: `_HIDDEN_VARIATION_SELECTOR_RE.search(command)`.
pub fn find_hidden_variation_selector(command: &str) -> Option<usize> {
    let chars: Vec<(usize, char)> = command.char_indices().collect();
    for (i, (byte, c)) in chars.iter().enumerate() {
        if !is_variation_selector(*c) {
            continue;
        }
        let prev = if i > 0 { Some(chars[i - 1].1) } else { None };
        if prev.is_some_and(is_emoji_presentation_base) {
            continue;
        }
        // Keycap exemption needs the whole sequence: VS16 alone, or VS15 +
        // keycap mark, after a digit/`#`/`*` is still flagged.
        if *c == '\u{fe0f}'
            && prev.is_some_and(|p| p.is_ascii_digit() || p == '#' || p == '*')
            && chars.get(i + 1).is_some_and(|&(_, n)| n == '\u{20e3}')
        {
            continue;
        }
        return Some(*byte);
    }
    None
}

/// True when the raw command carries a hidden variation selector.
///
/// PARITY: `_HIDDEN_VARIATION_SELECTOR_RE.search(command) is not None`.
/// Pass the RAW command: NFKC folding turns `ℹ` + VS16 into `i` + VS16.
pub fn contains_hidden_variation_selector(command: &str) -> bool {
    find_hidden_variation_selector(command).is_some()
}
