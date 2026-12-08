//! Structural checks on credential regexes before they join the redaction
//! prefix matcher.
//!
//! PARITY: `agent/redact_pattern_shape.py` @ a6d60ed (whole module, lines
//! 1-57). One scan over the pattern text (no regex engine involved): the
//! literal-prefix guarantee dies on a top-level alternation (`ab|.*` — the
//! prefix binds only the first branch; `ab(?:x|y)` is fine), and an
//! unbounded quantifier on a group containing one (`(a+)+`, `(a{2,})+`) is
//! the canonical ReDoS shape. Structural only; overlapping branches
//! (`(a|aa)+`) are not detected.
//!
//! Byte-index walking: regex pattern syntax is ASCII, so Python's character
//! indices and Rust byte indices agree (a non-ASCII pattern byte would only
//! appear inside a character class or an escaped atom, which the scanners
//! skip structurally).

/// Given `pattern[i] == "["`, return the index just past the closing `]`.
///
/// PARITY: `_skip_char_class` (upstream lines 4-9): a leading `]` is literal
/// (`[]...`), and a backslash atom skips both bytes.
pub fn skip_char_class(pattern: &str, mut i: usize) -> usize {
    let bytes = pattern.as_bytes();
    i += if bytes.get(i + 1) == Some(&b']') { 2 } else { 1 };
    while i < bytes.len() && bytes[i] != b']' {
        i += if bytes[i] == b'\\' { 2 } else { 1 };
    }
    i
}

/// True if an open-ended quantifier (`*`, `+`, `{m,}`) starts at
/// `pattern[j]`.
///
/// PARITY: `_unbounded_quantifier_follows` (upstream lines 12-22): `{m,}` is
/// open-ended; `{m}` / `{m,n}` are bounded; `{,m}` (a missing lower bound)
/// fails the digit check like Python's `"".isdigit()`.
pub fn unbounded_quantifier_follows(pattern: &str, j: usize) -> bool {
    let bytes = pattern.as_bytes();
    if j >= bytes.len() {
        return false;
    }
    match bytes[j] {
        b'*' | b'+' => true,
        b'{' => {
            let close = pattern[j..].find('}').map(|at| j + at);
            match close {
                Some(k) if k > j + 1 => {
                    let body = &pattern[j + 1..k];
                    let digits = &body[..body.len() - 1];
                    body.ends_with(',')
                        && !digits.is_empty()
                        && digits.chars().all(|c| c.is_ascii_digit())
                }
                _ => false,
            }
        }
        _ => false,
    }
}

/// One scan -> `(has_top_level_alternation, has_nested_unbounded_repeat)`.
///
/// PARITY: `_pattern_structure` (upstream lines 25-57). A top-level `|`
/// defeats the literal-prefix guarantee. An unbounded quantifier directly
/// after a group whose body contained an unbounded quantifier is the ReDoS
/// shape. An unmatched `)` is tolerated (upstream's pop guard). A `{m,}`
/// body is skipped whole; the walk never rescans escaped bytes.
pub fn pattern_structure(pattern: &str) -> (bool, bool) {
    let bytes = pattern.as_bytes();
    let mut top_level_alt = false;
    let mut nested = false;
    let mut contains_unbounded: Vec<bool> = vec![false];
    let mut i = 0;
    while i < bytes.len() {
        let ch = bytes[i];
        if ch == b'\\' {
            i += 2;
            continue;
        }
        if ch == b'[' {
            i = skip_char_class(pattern, i);
        } else if ch == b'(' {
            contains_unbounded.push(false);
        } else if ch == b')' {
            let inner = if contains_unbounded.len() > 1 {
                contains_unbounded.pop().unwrap_or(false)
            } else {
                false
            };
            if inner && unbounded_quantifier_follows(pattern, i + 1) {
                nested = true;
            }
            if let Some(outer) = contains_unbounded.last_mut() {
                *outer = *outer || inner;
            }
        } else if ch == b'|' && contains_unbounded.len() == 1 {
            top_level_alt = true;
        } else if unbounded_quantifier_follows(pattern, i) {
            if let Some(current) = contains_unbounded.last_mut() {
                *current = true;
            }
            if ch == b'{' {
                i = pattern[i..]
                    .find('}')
                    .map(|at| i + at)
                    .unwrap_or(bytes.len() - 1);
            }
        }
        i += 1;
    }
    (top_level_alt, nested)
}
