//! Edit the text of a string expression made of literals and f-strings.
//!
//! PARITY: scripts/move/pieces.py @ a6d60ed (whole module, 146 lines).
//!
//! A program or command can be one literal, an implicit concatenation, or an
//! f-string; its text is the evaluated literal parts with a placeholder for
//! each `{expression}`. An edit of that text is applied to the one literal
//! piece it falls in, in source spelling; an edit that crosses pieces,
//! touches a placeholder, or needs an escape the piece cannot spell gives
//! `None`.
//!
//! Divergence: upstream walks `libcst` nodes (`ConcatenatedString`,
//! `SimpleString`, `FormattedString`). Rust has no `libcst` dependency, so
//! the same shapes are modelled as [`StrNode`] with identical `prefix`,
//! `quote`, `raw`, and `evaluated` fields. `text_of` and `respell` keep the
//! upstream names, argument order, and `None` contract. The
//! `difflib.SequenceMatcher(autojunk=False)` opcode walk is ported as a
//! private Ratcliff-Obershelp matcher over Unicode scalar values with the
//! junk heuristic disabled, matching upstream opcode boundaries for the
//! inputs this module edits.
//!
//! Offsets are character (Unicode scalar) indices into the piece `raw`, plus
//! one past the end; `None` marks a piece that cannot be edited (evaluated
//! fallback or expression placeholder), exactly like upstream.

use std::collections::HashMap;

/// One editable literal span, or one uneditable expression placeholder.
///
/// Mirrors upstream `_Piece` (`node` is the piece position itself here).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// Source spelling of this span (`""` for placeholders).
    pub raw: String,
    /// Evaluated text of this span (marker for placeholders).
    pub text: String,
    /// Source offset of each text character, plus one past the end.
    /// `None` when the piece cannot be edited.
    pub offsets: Option<Vec<usize>>,
    /// Quote in use (`'`, `"`, `'''`, `"""`).
    pub quote: String,
    /// True inside an f-string (braces cannot be spelled).
    pub fstring: bool,
    /// True for `{expression}` placeholders (never editable).
    pub is_placeholder: bool,
}

/// A literal string with its source spelling and evaluated value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimpleString {
    /// Prefix as written (`""`, `"r"`, `"u"`, `"f"` combos; `"b"` rejected).
    pub prefix: String,
    /// Quote as written (`'`, `"`, `'''`, `"""`).
    pub quote: String,
    /// Inner source text (between the quotes).
    pub raw: String,
    /// Evaluated value (upstream `node.evaluated_value`).
    pub evaluated: String,
}

/// One part of an f-string: literal text or an expression placeholder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatPart {
    /// Raw inner literal text.
    Text(String),
    /// A `{expression}` (kept opaque; never edited).
    Expr,
}

/// An f-string with its source spelling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormattedString {
    /// Prefix as written (contains `f`/`F`, maybe `r`/`R`).
    pub prefix: String,
    /// Quote as written (`'`, `"`, `'''`, `"""`).
    pub quote: String,
    /// Parts in source order.
    pub parts: Vec<FormatPart>,
}

/// A string expression: one literal, one f-string, or an implicit
/// concatenation of two. Mirrors the `libcst` node types upstream accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StrNode {
    /// `SimpleString`.
    Simple(SimpleString),
    /// `FormattedString`.
    Formatted(FormattedString),
    /// `ConcatenatedString` (implicit adjacency).
    Concat(Box<StrNode>, Box<StrNode>),
}

impl StrNode {
    /// Build a plain literal node.
    pub fn simple(prefix: &str, quote: &str, raw: &str, evaluated: &str) -> Self {
        StrNode::Simple(SimpleString {
            prefix: prefix.to_string(),
            quote: quote.to_string(),
            raw: raw.to_string(),
            evaluated: evaluated.to_string(),
        })
    }

    /// Build an f-string node.
    pub fn formatted(prefix: &str, quote: &str, parts: Vec<FormatPart>) -> Self {
        StrNode::Formatted(FormattedString {
            prefix: prefix.to_string(),
            quote: quote.to_string(),
            parts,
        })
    }

    /// Build an implicit concatenation node.
    pub fn concat(left: StrNode, right: StrNode) -> Self {
        StrNode::Concat(Box::new(left), Box::new(right))
    }
}

/// The text `node` stands for and its pieces; `None` for anything but
/// literals and f-strings (bytes prefix, bad f-string escape).
pub fn text_of(node: &StrNode) -> Option<(String, Vec<Piece>)> {
    let mut pieces = Vec::new();
    if !collect(node, &mut pieces) {
        return None;
    }
    let text: String = pieces.iter().map(|p| p.text.as_str()).collect();
    Some((text, pieces))
}

fn collect(node: &StrNode, pieces: &mut Vec<Piece>) -> bool {
    match node {
        StrNode::Concat(left, right) => collect(left, pieces) && collect(right, pieces),
        StrNode::Simple(s) => {
            if s.prefix.to_ascii_lowercase().contains('b') {
                return false;
            }
            let raw_prefix = s.prefix.to_ascii_lowercase().contains('r');
            let (text, offsets) = if raw_prefix {
                let n = s.raw.chars().count();
                (s.raw.clone(), Some((0..=n).collect()))
            } else {
                match decode(&s.raw, false) {
                    Some((t, o)) => (t, Some(o)),
                    None => (s.evaluated.clone(), None),
                }
            };
            pieces.push(Piece {
                raw: s.raw.clone(),
                text,
                offsets,
                quote: s.quote.clone(),
                fstring: false,
                is_placeholder: false,
            });
            true
        }
        StrNode::Formatted(f) => {
            let raw_prefix = f.prefix.to_ascii_lowercase().contains('r');
            for part in &f.parts {
                match part {
                    FormatPart::Text(value) => {
                        let (text, offsets) = if raw_prefix {
                            let n = value.chars().count();
                            (value.clone(), Some((0..=n).collect()))
                        } else {
                            match decode(value, true) {
                                Some((t, o)) => (t, Some(o)),
                                None => return false,
                            }
                        };
                        pieces.push(Piece {
                            raw: value.clone(),
                            text,
                            offsets,
                            quote: f.quote.clone(),
                            fstring: true,
                            is_placeholder: false,
                        });
                    }
                    FormatPart::Expr => {
                        let marker = format!("__hermes_fexpr_{}__", pieces.len());
                        pieces.push(Piece {
                            raw: String::new(),
                            text: marker,
                            offsets: None,
                            quote: f.quote.clone(),
                            fstring: true,
                            is_placeholder: true,
                        });
                    }
                }
            }
            true
        }
    }
}

/// Evaluate the simple escapes of `raw`; `None` when it uses any other
/// escape. Returns the text and the source offset of each text character,
/// plus one past the end.
fn decode(raw: &str, fstring: bool) -> Option<(String, Vec<usize>)> {
    let chars: Vec<char> = raw.chars().collect();
    let mut text: Vec<char> = Vec::with_capacity(chars.len());
    let mut offsets: Vec<usize> = Vec::with_capacity(chars.len() + 1);
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        if c == '\\' {
            let following = chars.get(at + 1).copied();
            match following {
                Some('\n') => {
                    at += 2;
                    continue;
                }
                Some('n') | Some('t') | Some('\\') | Some('\'') | Some('"') => {
                    offsets.push(at);
                    text.push(match following {
                        Some('n') => '\n',
                        Some('t') => '\t',
                        Some('\\') => '\\',
                        Some('\'') => '\'',
                        _ => '"',
                    });
                    at += 2;
                }
                _ => return None,
            }
        } else if fstring && (c == '{' || c == '}') && chars.get(at + 1) == Some(&c) {
            offsets.push(at);
            text.push(c);
            at += 2;
        } else {
            offsets.push(at);
            text.push(c);
            at += 1;
        }
    }
    offsets.push(chars.len());
    Some((text.into_iter().collect(), offsets))
}

/// `node` whose text reads `new`; `None` when an edit crosses pieces or
/// cannot be spelled.
pub fn respell(node: &StrNode, pieces: &[Piece], new: &str) -> Option<StrNode> {
    let text: String = pieces.iter().map(|p| p.text.as_str()).collect();
    let text_chars: Vec<char> = text.chars().collect();
    let new_chars: Vec<char> = new.chars().collect();
    let mut starts: Vec<usize> = Vec::with_capacity(pieces.len());
    let mut at = 0;
    for piece in pieces {
        starts.push(at);
        at += piece.text.chars().count();
    }
    let mut raws: Vec<Vec<char>> = pieces
        .iter()
        .map(|p| p.raw.chars().collect())
        .collect();
    let edits: Vec<(char, usize, usize, usize, usize)> =
        opcodes(&text_chars, &new_chars)
            .into_iter()
            .filter(|(tag, _, _, _, _)| *tag != 'e')
            .collect();
    for (_, i1, i2, j1, j2) in edits.into_iter().rev() {
        let index = piece_at(&starts, pieces, i1, i2)?;
        let piece = &pieces[index];
        let inserted: Vec<char> = new_chars[j1..j2].to_vec();
        let inserted_text: String = inserted.iter().collect();
        let offsets = piece.offsets.as_ref()?;
        if !spellable(&inserted_text, piece) {
            return None;
        }
        let local1 = i1 - starts[index];
        let local2 = i2 - starts[index];
        if local2 > piece.text.chars().count()
            || local1 > local2
            || offsets.len() != piece.text.chars().count() + 1
        {
            return None;
        }
        let r1 = offsets[local1];
        let r2 = offsets[local2];
        if r1 > r2 || r2 > raws[index].len() {
            return None;
        }
        let mut next: Vec<char> = Vec::with_capacity(raws[index].len() + inserted.len());
        next.extend_from_slice(&raws[index][..r1]);
        next.extend_from_slice(&inserted);
        next.extend_from_slice(&raws[index][r2..]);
        raws[index] = next;
    }
    let new_raws: Vec<String> = raws.into_iter().map(|v| v.into_iter().collect()).collect();
    let mut cursor = 0;
    let rebuilt = rebuild(node, pieces, &new_raws, &mut cursor)?;
    if cursor != pieces.len() || cursor != new_raws.len() {
        return None;
    }
    Some(rebuilt)
}

fn rebuild(
    node: &StrNode,
    pieces: &[Piece],
    new_raws: &[String],
    cursor: &mut usize,
) -> Option<StrNode> {
    match node {
        StrNode::Concat(left, right) => {
            let l = rebuild(left, pieces, new_raws, cursor)?;
            let r = rebuild(right, pieces, new_raws, cursor)?;
            Some(StrNode::Concat(Box::new(l), Box::new(r)))
        }
        StrNode::Simple(s) => {
            if *cursor >= pieces.len() {
                return None;
            }
            if s.raw != pieces[*cursor].raw {
                return None;
            }
            let raw = new_raws[*cursor].clone();
            if pieces[*cursor].is_placeholder {
                return None;
            }
            *cursor += 1;
            Some(StrNode::Simple(SimpleString {
                prefix: s.prefix.clone(),
                quote: s.quote.clone(),
                raw,
                evaluated: s.evaluated.clone(),
            }))
        }
        StrNode::Formatted(f) => {
            let mut parts = Vec::with_capacity(f.parts.len());
            for part in &f.parts {
                if *cursor >= pieces.len() {
                    return None;
                }
                match part {
                    FormatPart::Text(v) => {
                        if pieces[*cursor].is_placeholder {
                            return None;
                        }
                        if *v != pieces[*cursor].raw {
                            return None;
                        }
                        let raw = new_raws[*cursor].clone();
                        *cursor += 1;
                        parts.push(FormatPart::Text(raw));
                    }
                    FormatPart::Expr => {
                        if new_raws[*cursor] != pieces[*cursor].raw {
                            return None;
                        }
                        *cursor += 1;
                        parts.push(FormatPart::Expr);
                    }
                }
            }
            Some(StrNode::Formatted(FormattedString {
                prefix: f.prefix.clone(),
                quote: f.quote.clone(),
                parts,
            }))
        }
    }
}

/// The literal piece holding `[i1, i2)`; an insertion between two pieces
/// goes to the one that starts there.
fn piece_at(starts: &[usize], pieces: &[Piece], i1: usize, i2: usize) -> Option<usize> {
    for (index, (start, piece)) in starts.iter().zip(pieces.iter()).enumerate() {
        let end = start + piece.text.chars().count();
        if (*start <= i1 && i1 < end) || (i1 == end && index == pieces.len() - 1) {
            return if i2 <= end { Some(index) } else { None };
        }
    }
    None
}

fn spellable(inserted: &str, piece: &Piece) -> bool {
    if inserted.contains('\\') {
        return false;
    }
    if let Some(q) = piece.quote.chars().next() {
        if inserted.contains(q) {
            return false;
        }
    }
    if piece.quote.len() == 1 && inserted.contains('\n') {
        return false;
    }
    if piece.fstring && (inserted.contains('{') || inserted.contains('}')) {
        return false;
    }
    true
}

// --- difflib.SequenceMatcher port (autojunk=False) ---

/// Opcode tag: `e`qual, `r`eplace, `d`elete, `i`nsert.
fn opcodes(a: &[char], b: &[char]) -> Vec<(char, usize, usize, usize, usize)> {
    let mut matcher = SeqMatcher::new(a.to_vec(), b.to_vec());
    let blocks = matcher.matching_blocks();
    let mut out = Vec::new();
    let mut i = 0;
    let mut j = 0;
    for (ai, bi, size) in blocks {
        let tag = if i < ai && j < bi {
            'r'
        } else if i < ai {
            'd'
        } else if j < bi {
            'i'
        } else {
            '\0'
        };
        if tag != '\0' {
            out.push((tag, i, ai, j, bi));
        }
        i = ai + size;
        j = bi + size;
        if size > 0 {
            out.push(('e', ai, i, bi, j));
        }
    }
    out
}

struct SeqMatcher {
    a: Vec<char>,
    b: Vec<char>,
    b2j: HashMap<char, Vec<usize>>,
}

impl SeqMatcher {
    fn new(a: Vec<char>, b: Vec<char>) -> Self {
        let mut b2j: HashMap<char, Vec<usize>> = HashMap::new();
        for (i, ch) in b.iter().enumerate() {
            b2j.entry(*ch).or_default().push(i);
        }
        Self { a, b, b2j }
    }

    fn find_longest_match(
        &self,
        alo: usize,
        ahi: usize,
        blo: usize,
        bhi: usize,
    ) -> (usize, usize, usize) {
        let mut besti = alo;
        let mut bestj = blo;
        let mut bestsize = 0;
        let mut j2len: HashMap<usize, usize> = HashMap::new();
        for i in alo..ahi {
            let mut newj2len: HashMap<usize, usize> = HashMap::new();
            let empty: Vec<usize> = Vec::new();
            let jdict = self.b2j.get(&self.a[i]).unwrap_or(&empty).clone();
            for j in jdict {
                if j < blo {
                    continue;
                }
                if j >= bhi {
                    break;
                }
                let prev = if j == 0 {
                    0
                } else {
                    j2len.get(&(j - 1)).copied().unwrap_or(0)
                };
                let k = prev + 1;
                newj2len.insert(j, k);
                if k > bestsize {
                    bestsize = k;
                    besti = i + 1 - k;
                    bestj = j + 1 - k;
                }
            }
            j2len = newj2len;
        }
        while besti > alo
            && bestj > blo
            && self.a[besti - 1] == self.b[bestj - 1]
        {
            besti -= 1;
            bestj -= 1;
            bestsize += 1;
        }
        while besti + bestsize < ahi
            && bestj + bestsize < bhi
            && self.a[besti + bestsize] == self.b[bestj + bestsize]
        {
            bestsize += 1;
        }
        (besti, bestj, bestsize)
    }

    fn matching_blocks(&mut self) -> Vec<(usize, usize, usize)> {
        let mut queue = vec![(0, self.a.len(), 0, self.b.len())];
        let mut matching = Vec::new();
        while let Some((alo, ahi, blo, bhi)) = queue.pop() {
            let (i, j, k) = self.find_longest_match(alo, ahi, blo, bhi);
            if k > 0 {
                matching.push((i, j, k));
                if alo < i && blo < j {
                    queue.push((alo, i, blo, j));
                }
                if i + k < ahi && j + k < bhi {
                    queue.push((i + k, ahi, j + k, bhi));
                }
            }
        }
        matching.sort_unstable();
        let mut merged: Vec<(usize, usize, usize)> = Vec::new();
        let (mut i1, mut j1, mut k1) = (0, 0, 0);
        let mut first = true;
        for (i2, j2, k2) in matching {
            if !first && i1 + k1 == i2 && j1 + k1 == j2 {
                k1 += k2;
            } else {
                if !first && k1 > 0 {
                    merged.push((i1, j1, k1));
                }
                i1 = i2;
                j1 = j2;
                k1 = k2;
                first = false;
            }
        }
        if !first && k1 > 0 {
            merged.push((i1, j1, k1));
        }
        merged.push((self.a.len(), self.b.len(), 0));
        merged
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_simple_escapes() {
        let (t, o) = decode("a\\n\\t\\\\\\'\\\"", false).expect("decodes");
        assert_eq!(t, "a\n\t\\'\"");
        assert_eq!(o.last(), Some(&11));
    }

    #[test]
    fn decode_rejects_other_escapes() {
        assert!(decode("\\x", false).is_none());
        assert!(decode("a\\", false).is_none());
    }
}
